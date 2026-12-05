//! Offscreen mode: the same application code without the headset, for automated tests and
//! screenshots.
//!
//! Nothing of the headset is opened (no motion sensor, cameras, controllers, display or
//! output lease). A [`Driver`] scripts the head (room pose, whether its position counts as
//! tracked) and both controllers (status, pose, trigger, thumbstick, buttons) frame by
//! frame, and may look at the application to decide (walk to the nearest target, ...).
//! Time is simulated: every frame advances it by exactly one frame period, so a run is
//! deterministic and as fast as the machine allows. The menu button goes through the same
//! tap/hold detector as on the headset ([`crate::MenuButton`]); an uncaptured tap is
//! reported as [`RuntimeEvent::Aligned`], or as [`RuntimeEvent::TapRefused`] when the
//! script says the cameras would refuse it ([`ScriptedHand::refuse_tap`]). A REALIGN
//! asked for is only acknowledged (the script decides which controllers are parked).
//!
//! The runtime's own interface (the activation flow and the menu, [`crate::activation`])
//! runs and is drawn exactly as on the headset, from the scripted controllers (their
//! ghosts and readiness are scripted here; live they come from the cameras).
//!
//! [`run_offscreen`] runs a whole script under a [`Driver`]; [`OffscreenRunner`] takes one
//! frame at a time from a caller that scripts from outside (a headless session of the
//! native library), with the same processing.
//!
//! The eye poses and fields of view come from the headset's calibration
//! ([`stored_optics`]: its profile's inline calibration, or the stored calibration of one
//! such headset saved in the captures folder), with or without a GPU: a run without it
//! fails at once, unless it asks for made-up optics ([`OffscreenOptions::synthetic_optics`],
//! for logic tests on machines that hold no calibration).
//! With a GPU (opened without any display), both eyes are rendered through the
//! application's own [`App::render`] into offscreen textures, and on the driver's request
//! both eye images are saved side by side (left eye left) as a PNG file. Without a GPU
//! (unit tests) only [`App::update`] runs.
//!
//! With [`OffscreenOptions::gpu_timing`] every rendered frame's eye passes are timed on the
//! GPU (timestamp queries, when the GPU has them: for measurement only, the application's
//! rendering needs no optional feature) and the report holds one [`FrameRecord`] per frame:
//! the driver's name for the situation ([`Driver::situation`]), the render scale, the GPU
//! time and the CPU times of the update and the render recording. The render scale is fixed
//! or dynamic ([`crate::scale`]) as on the headset: the eye textures are made at the largest
//! scale and each frame renders into its top-left part ([`EyeTargets::viewport`]); with GPU
//! timing at most a few frames are in flight, as in the headset's frame loop.
//!
//! The GPU is shared with the headset: while the live-test marker file `OWNER_TESTING`
//! ([`OWNER_TESTING_MARKER`]) exists in the captures folder ([`captures_dir`]; a live test
//! is running on the headset), a run with a GPU that honours it
//! ([`OffscreenOptions::wait_for_live_tests`]: the maintainer tools' offscreen modes and
//! this repository's own offscreen tests) does not start, and one under way pauses (checked
//! about every 2 s of real time; while the marker exists, every 30 s), until it is removed
//! ([`wait_while_owner_testing`]). A
//! HEADLESS SESSION of the shipped library never does: the marker is a convention of this
//! repository's maintainers, and an application's run (its tests, a build server) must not
//! block, silent and deaf to SIGTERM inside the session's open, because a file of that
//! name happens to exist.

use std::path::{Path, PathBuf};
use std::time::Instant;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use codebrix_hmd_core::glam::{Quat, Vec2, Vec3};
use codebrix_hmd_core::{ButtonSet, ControllerButton, Fov, Hand, HeadsetIdentity, Pose, StereoOptics};
use codebrix_hmd_display::wgpu;
use codebrix_hmd_profile::{HeadsetCalibrationSource, HeadsetProfile};
use codebrix_hmd_wmr::config::WmrConfig;

use crate::activation::Interface;
use crate::app::{App, Control, EyeTargets, Gpu, eye_views};
use crate::input::{FrameInput, HandInput, HandStatus, MenuButton, MenuSignal, RecentreChord, RuntimeEvent};
use crate::png;
use crate::scale::{RenderScale, ScaleController, render_size};
use crate::stats::TimeStats;

/// One scripted controller for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptedHand {
    /// Where it is in its life.
    pub status: HandStatus,
    /// Its pose (room coordinates), when it has one.
    pub pose_room: Option<Pose>,
    /// Whether its position counts as measured.
    pub position_tracked: bool,
    /// Trigger, 0 to 1.
    pub trigger: f32,
    /// Grip, 0 to 1 (the grip button held counts as 1 whatever this says).
    pub grip: f32,
    /// Thumbstick.
    pub thumbstick: Vec2,
    /// Where a finger rests on the trackpad (`None`: untouched).
    pub trackpad: Option<Vec2>,
    /// Buttons held (the menu button goes through the tap/hold detector).
    pub buttons: ButtonSet,
    /// A tap would align it now (the ready cue).
    pub tap_ready: bool,
    /// Its camera ghost while parked (room coordinates, fade).
    pub ghost: Option<(Pose, f32)>,
    /// A menu tap of this parked controller is refused with this hint (as the cameras would
    /// refuse it live) instead of aligning it.
    pub refuse_tap: Option<String>,
    /// Connected, but its reports have stopped arriving (its link failing).
    pub silent: bool,
    /// Its battery reading, percent (`None`: none yet).
    pub battery_percent: Option<u8>,
}

impl ScriptedHand {
    /// No controller.
    pub const ABSENT: ScriptedHand = ScriptedHand {
        status: HandStatus::Absent,
        pose_room: None,
        position_tracked: false,
        trigger: 0.0,
        grip: 0.0,
        thumbstick: Vec2::ZERO,
        trackpad: None,
        buttons: ButtonSet::EMPTY,
        tap_ready: false,
        ghost: None,
        refuse_tap: None,
        silent: false,
        battery_percent: None,
    };

    /// A controller following the hand at `pose_room` (position a stand-in), nothing held.
    pub fn ready(pose_room: Pose) -> Self {
        Self { status: HandStatus::Ready, pose_room: Some(pose_room), ..Self::ABSENT }
    }
}

/// The scripted head and controllers for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptedFrame {
    /// The head, room coordinates.
    pub head_room: Pose,
    /// Whether the head position counts as tracked.
    pub head_position_tracked: bool,
    /// Both controllers, index with [`Hand::index`].
    pub hands: [ScriptedHand; 2],
    /// Recentre before this frame (as the runtime does on the Windows-button chord, which
    /// scripted controllers can also press).
    pub recentre: bool,
    /// Headset volume button presses this frame: +1 up, -1 down, 0 none.
    pub volume: i32,
    /// Moves the play space before this frame so that the head is at this world point (x
    /// and z; the height is kept) looking along this world heading (radians, positive
    /// left, 0 = -Z): for measurement scripts that visit places.
    pub teleport: Option<(Vec3, f32)>,
    /// The wear sensor (`None`: no reading, taken as worn); a change from not worn to worn
    /// is [`RuntimeEvent::PutOn`] (and recentres unless switched off), the other way
    /// [`RuntimeEvent::TakenOff`].
    pub worn: Option<bool>,
}

impl ScriptedFrame {
    /// The head at `head_room`, tracked, no controllers, nothing pressed.
    pub fn head(head_room: Pose) -> Self {
        Self { head_room, head_position_tracked: true, hands: [ScriptedHand::ABSENT, ScriptedHand::ABSENT], recentre: false, volume: 0, teleport: None, worn: None }
    }
}

/// What a driver wants after a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Save both eye images now under `name` (a file name without extension).
    Capture {
        /// File name without extension.
        name: String,
        /// What the image should show (printed with the path).
        note: String,
    },
    /// The script is done (successfully).
    Finish,
    /// The script failed (the message says why).
    Fail(String),
}

/// Scripts the head and controllers of an offscreen run; see the [module documentation](self).
pub trait Driver<A: App> {
    /// The head and controllers for the frame at `time` seconds.
    fn frame(&mut self, time: f64, app: &A, control: &Control) -> ScriptedFrame;

    /// Called after each frame's update (before its rendering): captures to take, or the
    /// end of the script.
    fn after(&mut self, time: f64, app: &A, control: &Control) -> Vec<Step>;

    /// The name of the situation the frame just updated shows (for example "clearing"),
    /// recorded with its measurements; `None`: not one being measured.
    fn situation(&self) -> Option<String> {
        None
    }
}

/// Settings of an offscreen run.
#[derive(Debug, Clone, PartialEq)]
pub struct OffscreenOptions {
    /// The headset profile of the headset the run stands in for (required): its optics
    /// ([`stored_optics`], unless [`synthetic_optics`](Self::synthetic_optics)) and its
    /// panel size.
    pub profile: Option<Arc<HeadsetProfile>>,
    /// Use made-up optics ([`synthetic_optics`]) instead of the headset's calibration: for
    /// tests on machines that hold no stored calibration.
    pub synthetic_optics: bool,
    /// Recentre when the scripted wear sensor says the headset was put on.
    pub recentre_on_put_on: bool,
    /// Where captures go (`None`: captures are skipped).
    pub dir: Option<PathBuf>,
    /// Open a GPU (without a display) and render; `false`: only update (tests).
    pub gpu: bool,
    /// Eye image size at render scale 1, pixels; `None`: the profile's panel half (half
    /// its native mode's width, its height).
    pub eye_size: Option<(u32, u32)>,
    /// The render scale: the eye textures are `eye_size` times its largest value.
    pub scale: RenderScale,
    /// Time each rendered frame's eye passes on the GPU (timestamp queries, when the GPU
    /// has them) and keep at most a few frames in flight.
    pub gpu_timing: bool,
    /// Simulated frame rate, Hz.
    pub frame_rate: f64,
    /// Render every this many frames (captures are always rendered).
    pub render_every: u32,
    /// Give up after this much simulated time, seconds.
    pub max_seconds: f64,
    /// Print a line for each capture.
    pub verbose: bool,
    /// Honour the live-test marker (see the module documentation): wait before opening the
    /// GPU, and pause between frames, while it exists. True by default (the maintainer
    /// tools); a headless session of the library turns it off.
    pub wait_for_live_tests: bool,
}

impl Default for OffscreenOptions {
    /// No profile (one must be given), no captures, no GPU, the profile's panel half at a
    /// fixed scale of 0.7 (on the Samsung HMD Odyssey 1008 x 1120 eyes: about half the
    /// pixels of scale 1, a quarter of the fixed default 1.4 of
    /// [`crate::args::DEFAULT_SCALE`]), no GPU timing, 90 Hz, render every frame, at most
    /// 20 minutes.
    fn default() -> Self {
        Self {
            profile: None,
            synthetic_optics: false,
            recentre_on_put_on: true,
            dir: None,
            gpu: false,
            eye_size: None,
            scale: RenderScale::Fixed(0.7),
            gpu_timing: false,
            frame_rate: 90.0,
            render_every: 1,
            max_seconds: 1200.0,
            verbose: true,
            wait_for_live_tests: true,
        }
    }
}

/// What an offscreen run did.
#[derive(Debug, Clone, PartialEq)]
pub struct OffscreenReport {
    /// Frames updated.
    pub frames: u64,
    /// Frames rendered.
    pub rendered: u64,
    /// Simulated time, seconds.
    pub seconds: f64,
    /// Files written, with what each shows.
    pub captures: Vec<(PathBuf, String)>,
    /// CPU time of [`App::update`] per frame, microseconds.
    pub update_us: Option<TimeStats>,
    /// CPU time of [`App::render`] (recording and submitting) per rendered frame,
    /// microseconds.
    pub render_us: Option<TimeStats>,
    /// The application asked to quit.
    pub quit: bool,
    /// The driver finished the script.
    pub finished: bool,
    /// The GPU's name, when one was used.
    pub gpu_name: Option<String>,
    /// Whether the eye passes were timed on the GPU.
    pub gpu_timed: bool,
    /// One record per frame.
    pub records: Vec<FrameRecord>,
}

/// What one frame of an offscreen run did.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameRecord {
    /// Simulated time, seconds.
    pub time: f64,
    /// The driver's situation ([`Driver::situation`]).
    pub situation: Option<String>,
    /// CPU time of [`App::update`], microseconds.
    pub update_us: f64,
    /// Whether the frame was rendered.
    pub rendered: bool,
    /// The render scale it was rendered at.
    pub scale: f32,
    /// CPU time of [`App::render`] (recording) and the submit, microseconds.
    pub render_us: f64,
    /// GPU time of both eye passes (left pass's start to right pass's end), milliseconds.
    pub gpu_ms: Option<f64>,
}

/// GPU times of a set of frames: mean, 99th percentile and largest, milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuSummary {
    /// Frames timed.
    pub frames: usize,
    /// Mean.
    pub mean_ms: f64,
    /// 99th percentile.
    pub p99_ms: f64,
    /// Largest.
    pub max_ms: f64,
    /// Mean render scale.
    pub mean_scale: f32,
    /// Frames over `budget_ms` (as given to [`OffscreenReport::situations`]).
    pub over_budget: usize,
}

impl OffscreenReport {
    /// Per situation, in the order first seen: the GPU times of its timed frames (frames
    /// over `budget_ms` counted).
    pub fn situations(&self, budget_ms: f64) -> Vec<(String, GpuSummary)> {
        let mut names: Vec<String> = Vec::new();
        for r in &self.records {
            if let Some(n) = &r.situation
                && !names.contains(n)
            {
                names.push(n.clone());
            }
        }
        names
            .into_iter()
            .filter_map(|n| {
                let frames: Vec<&FrameRecord> = self.records.iter().filter(|r| r.situation.as_deref() == Some(n.as_str()) && r.gpu_ms.is_some()).collect();
                let times: Vec<f64> = frames.iter().filter_map(|r| r.gpu_ms).collect();
                let s = TimeStats::of(&times)?;
                let mean_scale = frames.iter().map(|r| r.scale).sum::<f32>() / frames.len() as f32;
                let over_budget = times.iter().filter(|t| **t > budget_ms).count();
                Some((n, GpuSummary { frames: times.len(), mean_ms: s.mean, p99_ms: s.p99, max_ms: s.max, mean_scale, over_budget }))
            })
            .collect()
    }

    /// The frames whose CPU time (update plus render) is above `ms` milliseconds:
    /// (simulated time, situation, update ms, render ms).
    pub fn cpu_hitches(&self, ms: f64) -> Vec<(f64, Option<String>, f64, f64)> {
        self.records
            .iter()
            .filter(|r| (r.update_us + r.render_us) / 1000.0 > ms)
            .map(|r| (r.time, r.situation.clone(), r.update_us / 1000.0, r.render_us / 1000.0))
            .collect()
    }
}

/// The GPU without any display.
struct OffscreenGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    name: String,
    timestamps: bool,
    /// The device draws both eyes in one pass when asked (`Features::MULTIVIEW`, two views).
    multiview: bool,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Opens the GPU with no display; asks for timestamp queries when `timing` and the GPU has
/// them (for measurement only, as the headset display does), and for multiview (two views) when
/// the GPU has it, as the headset display does.
fn open_gpu(timing: bool) -> Result<OffscreenGpu, String> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
    let adapter = block_on(instance.request_adapter(&options)).map_err(|e| format!("no GPU: {e}"))?;
    let timestamps = timing && adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let multiview = adapter.features().contains(wgpu::Features::MULTIVIEW) && adapter.limits().max_multiview_view_count >= 2;
    let mut features = if timestamps { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() };
    let mut limits = wgpu::Limits::default();
    if multiview {
        features |= wgpu::Features::MULTIVIEW;
        limits.max_multiview_view_count = 2;
    }
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("codebrix-hmd-runtime offscreen"), required_features: features, required_limits: limits, ..Default::default() }))
        .map_err(|e| format!("GPU device: {e}"))?;
    Ok(OffscreenGpu { device, queue, name: adapter.get_info().name, timestamps, multiview })
}

const SLOT_IDLE: u8 = 0;
const SLOT_MAPPING: u8 = 1;
const SLOT_READY: u8 = 2;
const SLOT_FAILED: u8 = 3;

/// One frame's timestamp queries: the set, its resolve and read-back buffers, and which
/// record they belong to.
struct TimerSlot {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    state: Arc<AtomicU8>,
    record: Option<usize>,
}

/// A ring of per-frame timestamp queries, read back without stalling (a slot is waited for
/// only when it comes round again: this also bounds the frames in flight).
struct FrameTimer {
    slots: Vec<TimerSlot>,
    period_ns: f64,
}

impl FrameTimer {
    fn new(gpu: &OffscreenGpu, slots: usize) -> Self {
        let slots = (0..slots)
            .map(|_| TimerSlot {
                set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("codebrix-hmd-runtime offscreen timestamps"), ty: wgpu::QueryType::Timestamp, count: 2 }),
                resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
                readback: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
                state: Arc::new(AtomicU8::new(SLOT_IDLE)),
                record: None,
            })
            .collect();
        Self { slots, period_ns: f64::from(gpu.queue.get_timestamp_period()) }
    }

    /// Frees slot `slot` for a new frame (waiting for its read-back if needed), collecting
    /// finished measurements into `records` (and `done`: (record, milliseconds)).
    fn prepare(&mut self, gpu: &OffscreenGpu, slot: usize, records: &mut [FrameRecord], done: &mut Vec<(usize, f64)>) {
        if self.slots[slot].state.load(Ordering::Acquire) == SLOT_MAPPING {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.harvest(records, done);
    }

    /// Collects every finished read-back.
    fn harvest(&mut self, records: &mut [FrameRecord], done: &mut Vec<(usize, f64)>) {
        for s in &mut self.slots {
            match s.state.load(Ordering::Acquire) {
                SLOT_READY => {
                    let t: Vec<u64> = s.readback.get_mapped_range(..).as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
                    s.readback.unmap();
                    if let Some(record) = s.record.take()
                        && t[0] != 0
                        && t[1] > t[0]
                    {
                        let ms = (t[1] - t[0]) as f64 * self.period_ns / 1e6;
                        records[record].gpu_ms = Some(ms);
                        done.push((record, ms));
                    }
                    s.state.store(SLOT_IDLE, Ordering::Release);
                }
                SLOT_FAILED => {
                    s.record = None;
                    s.state.store(SLOT_IDLE, Ordering::Release);
                }
                _ => {}
            }
        }
    }

    fn writes(&self, slot: usize, begin: bool) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites { query_set: &self.slots[slot].set, beginning_of_pass_write_index: begin.then_some(0), end_of_pass_write_index: (!begin).then_some(1) }
    }

    /// Resolves slot `slot`'s queries (in a command buffer of its own, submitted after the
    /// frame's) and starts reading them back.
    fn finish(&mut self, gpu: &OffscreenGpu, slot: usize, record: usize) {
        let s = &mut self.slots[slot];
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&s.set, 0..2, &s.resolve, 0);
        encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.readback, 0, Some(16));
        gpu.queue.submit([encoder.finish()]);
        s.record = Some(record);
        s.state.store(SLOT_MAPPING, Ordering::Release);
        let state = Arc::clone(&s.state);
        s.readback.map_async(wgpu::MapMode::Read, .., move |r| state.store(if r.is_ok() { SLOT_READY } else { SLOT_FAILED }, Ordering::Release));
    }
}

/// Drives a wgpu future to completion (they are ready at once on native).
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// The captures folder, decided at run time: `$CODEBRIX_HMD_CAPTURES`, else
/// `$XDG_DATA_HOME/codebrix-hmd/captures`, else `~/.local/share/codebrix-hmd/captures`,
/// else `codebrix-hmd/captures` in the system's temporary folder (the one function for it
/// is [`codebrix_hmd_core::captures_dir`]; re-exported here so that this crate's
/// recordings, session logs and offscreen files all use it under the same name).
pub use codebrix_hmd_core::captures_dir;

/// The live-test marker: while this file exists in the captures folder ([`captures_dir`])
/// a live test is running on the headset, whose GPU is shared (a VR session misses
/// refreshes when anything else loads the GPU or the CPU): offscreen GPU work must not
/// start (or go on) then. Whoever runs a live test creates it before and removes it after.
pub const OWNER_TESTING_MARKER: &str = "OWNER_TESTING";

/// Whether the live-test marker ([`OWNER_TESTING_MARKER`]) exists.
pub fn owner_testing() -> bool {
    captures_dir().join(OWNER_TESTING_MARKER).exists()
}

/// Waits while the live-test marker exists, checking every 30 s (printing why).
pub fn wait_while_owner_testing() {
    let mut said = false;
    while owner_testing() {
        if !said {
            println!("offscreen: {} exists (a live test is running on the headset): waiting before using the GPU, checking every 30 s", captures_dir().join(OWNER_TESTING_MARKER).display());
            said = true;
        }
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
    if said {
        println!("offscreen: the marker is gone; going on");
    }
}

/// The file name, in the captures folder, of the stored calibration of a headset of the
/// profile's model that offscreen rendering takes its lens optics from:
/// `PROFILE-ID-calibration.json` (for the Samsung HMD Odyssey
/// `samsung-hmd-odyssey-calibration.json`).
pub fn stored_calibration_file(profile: &HeadsetProfile) -> String {
    format!("{}-calibration.json", profile.id)
}

/// A headset's optics without the headset: the profile's inline calibration, or, for a
/// model that supplies its calibration itself, the stored calibration of one headset of
/// it ([`stored_calibration_file`] in the captures folder, [`captures_dir`]), read by the
/// family's procedure. That file is read at run time and is not part of any build: put
/// one there, for example a development headset's calibration from a test fixture, or the
/// configuration `hmd-tool info` saves as `SERIAL-config.json` in the captures folder,
/// copied to that name.
pub fn stored_optics(profile: &HeadsetProfile) -> Result<StereoOptics, String> {
    let calibration = match &profile.calibration {
        HeadsetCalibrationSource::Inline(inline) => (**inline).clone(),
        HeadsetCalibrationSource::Device(_) => {
            let path = captures_dir().join(stored_calibration_file(profile));
            let json = std::fs::read(&path).map_err(|e| {
                format!(
                    "{}: {e} (offscreen rendering needs the stored calibration of a {}: copy one there, for example the configuration that hmd-tool info saves as SERIAL-config.json)",
                    path.display(),
                    profile.name
                )
            })?;
            WmrConfig::parse(&json).map_err(|e| e.to_string())?.to_core(HeadsetIdentity::default())
        }
    };
    StereoOptics::from_calibration(&calibration).map_err(|e| e.to_string())
}

/// The eye images as the headset display makes them: ONE texture of two layers (left 0, right
/// 1) with a 2D view of each layer and a 2D-array view of both (multiview), sampleable (the
/// water's capture reads the eye picture).
struct Eyes {
    texture: wgpu::Texture,
    views: [wgpu::TextureView; 2],
    array: wgpu::TextureView,
}

fn eye_textures(device: &wgpu::Device, size: (u32, u32)) -> Eyes {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("codebrix-hmd-runtime offscreen eyes"),
        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let views = [0u32, 1].map(|layer| {
        texture.create_view(&wgpu::TextureViewDescriptor { label: Some("codebrix-hmd-runtime offscreen eye"), dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() })
    });
    let array = texture.create_view(&wgpu::TextureViewDescriptor { label: Some("codebrix-hmd-runtime offscreen eyes (array)"), dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    Eyes { texture, views, array }
}

/// Reads both eye images back (the part `size` rendered, from the top-left corner): RGBA8
/// rows top first, tightly packed, left then right.
fn read_back(gpu: &OffscreenGpu, eyes: &Eyes, size: (u32, u32)) -> Result<[Vec<u8>; 2], String> {
    let (w, h) = size;
    let padded = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let mut images = Vec::new();
    for layer in 0..2u32 {
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("codebrix-hmd-runtime readback"),
            size: u64::from(padded * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &eyes.texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let mapped = buffer.get_mapped_range(..);
        let mut image = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            image.extend_from_slice(&mapped[(y * padded) as usize..(y * padded + w * 4) as usize]);
        }
        images.push(image);
    }
    let right = images.pop().expect("two eyes");
    let left = images.pop().expect("two eyes");
    Ok([left, right])
}

/// Reads both eye images back and writes them side by side as PNG.
fn capture(gpu: &OffscreenGpu, eyes: &Eyes, size: (u32, u32), path: &Path) -> Result<(), String> {
    let (w, h) = size;
    let images = read_back(gpu, eyes, size)?;
    let mut rgb = Vec::with_capacity((w * 2 * h * 3) as usize);
    for y in 0..h as usize {
        for image in &images {
            for px in image[y * w as usize * 4..(y + 1) * w as usize * 4].as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
        }
    }
    std::fs::write(path, png::encode_rgb(w * 2, h, &rgb)).map_err(|e| format!("{}: {e}", path.display()))
}

/// The eye separation of [`synthetic_optics`], metres.
pub const SYNTHETIC_EYE_SEPARATION: f32 = 0.064;
/// The tangent of each edge of [`synthetic_optics`]' fields of view (about 50 degrees to
/// every side).
pub const SYNTHETIC_FOV_TANGENT: f64 = 1.2;

/// Made-up optics for runs without any calibration (tests on machines that hold none):
/// both eyes level, looking straight ahead, [`SYNTHETIC_EYE_SEPARATION`] apart at the head
/// frame's origin, each with a symmetric field of view whose edges are at the tangent
/// [`SYNTHETIC_FOV_TANGENT`]. No headset has these optics: pictures made with them are
/// only for logic tests, never for judging what a wearer sees.
pub fn synthetic_optics() -> ([Pose; 2], [Fov; 2]) {
    let half = SYNTHETIC_EYE_SEPARATION / 2.0;
    let t = SYNTHETIC_FOV_TANGENT;
    let fov = Fov::from_tangents(-t, t, t, -t);
    ([Pose::new(Quat::IDENTITY, Vec3::new(-half, 0.0, 0.0)), Pose::new(Quat::IDENTITY, Vec3::new(half, 0.0, 0.0))], [fov, fov])
}

fn hand_from_script(hand: Hand, s: &ScriptedHand, menu: MenuSignal) -> HandInput {
    if s.status == HandStatus::Absent {
        return HandInput { menu, ..HandInput::absent(hand) };
    }
    HandInput {
        hand,
        status: s.status,
        pose_room: if s.status == HandStatus::Calibrating { None } else { s.pose_room },
        position_tracked: s.position_tracked,
        trigger: s.trigger,
        grip: if s.buttons.contains(ControllerButton::Grip) { 1.0 } else { s.grip.clamp(0.0, 1.0) },
        thumbstick: if s.silent { Vec2::ZERO } else { s.thumbstick },
        trackpad: if s.silent { None } else { s.trackpad },
        buttons: s.buttons,
        menu,
        tap_ready: s.tap_ready,
        ghost: s.ghost.filter(|_| s.status == HandStatus::Parked),
        silent: s.silent,
        battery_percent: s.battery_percent,
    }
}

/// An offscreen run taken one frame at a time ([`step`](Self::step)): what
/// [`run_offscreen`] drives with its [`Driver`], and what a caller that scripts frame by
/// frame from outside (a headless session) uses directly. See the
/// [module documentation](self).
pub struct OffscreenRunner {
    options: OffscreenOptions,
    optics: Option<StereoOptics>,
    eye_poses: [Pose; 2],
    fovs: [Fov; 2],
    eye_size: (u32, u32),
    texture_size: (u32, u32),
    gpu: Option<OffscreenGpu>,
    eyes: Option<Eyes>,
    timer: Option<FrameTimer>,
    marker_checked: Instant,
    menus: [MenuButton; 2],
    chord: RecentreChord,
    scaler: ScaleController,
    interface: Interface,
    worn: Option<bool>,
    last_head_world: Option<Pose>,
    last_viewport: Option<(u32, u32)>,
    frame: u64,
    report: OffscreenReport,
    update_us: Vec<f64>,
    render_us: Vec<f64>,
    timed: Vec<(usize, f64)>,
}

impl OffscreenRunner {
    /// Prepares a run of `app`: the optics, the GPU (when [`OffscreenOptions::gpu`]; the
    /// application's and the runtime interface's GPU objects are made now) and the output
    /// folder.
    pub fn new<A: App>(app: &mut A, options: &OffscreenOptions) -> Result<Self, String> {
        let profile = options.profile.as_ref().ok_or("offscreen: no headset profile given (OffscreenOptions::profile)")?;
        let (optics, eye_poses, fovs) = if options.synthetic_optics {
            let (poses, fovs) = synthetic_optics();
            (None, poses, fovs)
        } else {
            let optics = stored_optics(profile)?;
            let poses = optics.eye_poses_with_separation(optics.eye_separation());
            let fovs = [optics.eyes[0].fov, optics.eyes[1].fov];
            (Some(optics), poses, fovs)
        };
        let native = profile.display.native_mode;
        let eye_size = options.eye_size.unwrap_or((native.width / 2, native.height));
        if eye_size.0 == 0 || eye_size.1 == 0 {
            return Err(format!("offscreen: the eye size {}x{} is empty", eye_size.0, eye_size.1));
        }
        if options.gpu && options.wait_for_live_tests {
            wait_while_owner_testing();
        }
        let gpu = if options.gpu { Some(open_gpu(options.gpu_timing)?) } else { None };
        let texture_size = render_size(eye_size, options.scale.max(), (8192, 8192));
        let eyes = gpu.as_ref().map(|g| eye_textures(&g.device, texture_size));
        let timer = gpu.as_ref().filter(|g| g.timestamps).map(|g| FrameTimer::new(g, 3));
        let mut interface = Interface::new();
        if let Some(g) = &gpu {
            let gpu_ref = Gpu { device: &g.device, queue: &g.queue, eye_format: FORMAT, optics: optics.as_ref(), adapter_name: &g.name, eye_texture_size: texture_size };
            app.init_gpu(&gpu_ref);
            interface.init_gpu(&gpu_ref);
        }
        if let Some(dir) = &options.dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let report = OffscreenReport {
            frames: 0,
            rendered: 0,
            seconds: 0.0,
            captures: Vec::new(),
            update_us: None,
            render_us: None,
            quit: false,
            finished: false,
            gpu_name: gpu.as_ref().map(|g| g.name.clone()),
            gpu_timed: timer.is_some(),
            records: Vec::new(),
        };
        Ok(Self {
            options: options.clone(),
            optics,
            eye_poses,
            fovs,
            eye_size,
            texture_size,
            gpu,
            eyes,
            timer,
            marker_checked: Instant::now(),
            menus: [MenuButton::default(); 2],
            chord: RecentreChord::default(),
            scaler: ScaleController::new(options.scale),
            interface,
            worn: None,
            last_head_world: None,
            last_viewport: None,
            frame: 0,
            report,
            update_us: Vec::new(),
            render_us: Vec::new(),
            timed: Vec::new(),
        })
    }

    /// The simulated time of the next frame, seconds.
    pub fn time(&self) -> f64 {
        self.frame as f64 / self.options.frame_rate
    }

    /// Frames run so far.
    pub fn frames(&self) -> u64 {
        self.frame
    }

    /// The GPU's name, when one is used.
    pub fn gpu_name(&self) -> Option<&str> {
        self.gpu.as_ref().map(|g| g.name.as_str())
    }

    /// Each eye texture's size, pixels (the eye size at the largest render scale).
    pub fn eye_texture_size(&self) -> (u32, u32) {
        self.texture_size
    }

    /// The eye size at render scale 1, pixels.
    pub fn eye_size(&self) -> (u32, u32) {
        self.eye_size
    }

    /// The runtime's own interface (the activation flow and the menu).
    pub fn interface(&self) -> &Interface {
        &self.interface
    }

    /// What the run has done so far (its records, captures, ...).
    pub fn report(&self) -> &OffscreenReport {
        &self.report
    }

    /// Runs one frame with `scripted`: the runtime's input processing (menu buttons,
    /// recentre chord, volume, wear sensor, teleport), the runtime interface's update, the
    /// application's update, `after` (called with the frame's time, the application and the
    /// control after the update: it returns the [`Step`]s wanted and the frame's situation
    /// name), then, with a GPU, the rendering of the application and the interface and the
    /// captures asked for. Returns the steps `after` returned (a [`Step::Fail`] is returned
    /// as an error).
    pub fn step<A: App>(
        &mut self,
        app: &mut A,
        scripted: &ScriptedFrame,
        control: &mut Control,
        after: &mut dyn FnMut(f64, &A, &Control) -> (Vec<Step>, Option<String>),
    ) -> Result<Vec<Step>, String> {
        let frame = self.frame;
        let dt = 1.0 / self.options.frame_rate;
        let time = frame as f64 * dt;
        if time > self.options.max_seconds {
            return Err(format!("the script did not finish within {} s of simulated time", self.options.max_seconds));
        }
        let mut events = Vec::new();
        let windows = scripted.hands.clone().map(|h| (h.status != HandStatus::Absent).then(|| h.buttons.contains(ControllerButton::System)));
        let chord_fired = self.chord.update(windows, time);
        match scripted.volume.signum() {
            1 => events.push(RuntimeEvent::VolumeUp),
            -1 => events.push(RuntimeEvent::VolumeDown),
            _ => {}
        }
        // The wear sensor: a change is an event; putting it on recentres (unless switched
        // off), as on the headset.
        // As live: taken off only after a reading of worn; put on after a reading of not
        // worn, or as the first reading after the first frame (the sensor reports changes
        // only, and a session starts with the headset off the head).
        let mut put_on = false;
        if scripted.worn.is_some() && scripted.worn != self.worn {
            match (self.worn, scripted.worn) {
                (Some(true), Some(false)) => events.push(RuntimeEvent::TakenOff),
                (Some(false), Some(true)) | (None, Some(true)) if frame > 0 => {
                    events.push(RuntimeEvent::PutOn);
                    put_on = self.options.recentre_on_put_on;
                }
                _ => {}
            }
            self.worn = scripted.worn;
        }
        // (Offscreen the script decides which controllers are parked: a REALIGN asked for
        // is only acknowledged.)
        control.realign = false;
        if (scripted.recentre || control.recentre || chord_fired || put_on) && frame > 0 {
            control.recentre = false;
            if let Some(before) = self.last_head_world {
                control.keep_world_over_recentre(&before, &scripted.head_room);
            }
            events.push(RuntimeEvent::Recentred);
        }
        if let Some((at, heading)) = scripted.teleport {
            control.space.place_head(&scripted.head_room, at, heading);
        }
        // (While the loading display is up a tap aligns nothing: the activation flow waits.)
        // (Inputs only: a menu tap aligns nothing - it is the application's, and the menu's.)
        let inputs_only = control.controller_use == crate::input::ControllerUse::InputsOnly;
        let capture_taps = control.capture_menu_taps || self.interface.captures_taps() || control.loading.is_some() || inputs_only;
        let mut hands = [HandInput::absent(Hand::Left), HandInput::absent(Hand::Right)];
        for hand in [Hand::Left, Hand::Right] {
            let s = &scripted.hands[hand.index()];
            let held = (s.status != HandStatus::Absent && !s.silent).then(|| s.buttons.contains(ControllerButton::Menu));
            let d = self.menus[hand.index()].update(held, time);
            let mut signal = MenuSignal { hold_progress: d.hold_progress, hold_completed: d.hold_completed, tap: false };
            if d.tap {
                if capture_taps {
                    signal.tap = true;
                } else if s.status != HandStatus::Parked {
                    // (Live, a tap of an active controller aligns it again with the head or
                    // is judged by the cameras; offscreen it is reported as aligned.)
                    events.push(RuntimeEvent::Aligned(hand));
                } else if let Some(hint) = &s.refuse_tap {
                    events.push(RuntimeEvent::TapRefused(hand, hint.clone(), format!("scripted refusal: {hint}")));
                } else {
                    events.push(RuntimeEvent::Aligned(hand));
                }
            }
            hands[hand.index()] = hand_from_script(hand, s, signal);
            if inputs_only {
                crate::input::inputs_only(&mut hands[hand.index()]);
            }
        }
        let scale = self.scaler.scale();
        let mut input = FrameInput {
            time,
            dt: if frame == 0 { 0.0 } else { dt as f32 },
            head_room: scripted.head_room,
            head_position_tracked: scripted.head_position_tracked,
            hands,
            events,
            worn: Some(scripted.worn.unwrap_or(true)),
            lens_separation: None,
            eye_separation: self.eye_poses[0].position.distance(self.eye_poses[1].position),
            render_scale: scale,
            menu_open: false,
            menu_highlighted: None,
            realigning: false,
        };
        self.interface.update(&mut input, control);
        let begun = Instant::now();
        app.update(&input, control);
        let update = begun.elapsed().as_secs_f64() * 1e6;
        self.update_us.push(update);
        self.interface.layout(&input, control);
        let head_world = control.space.pose_to_world(&scripted.head_room);
        self.last_head_world = Some(head_world);
        let (steps, situation) = after(time, app, control);
        let record_index = self.report.records.len();
        self.report.records.push(FrameRecord { time, situation, update_us: update, rendered: false, scale, render_us: 0.0, gpu_ms: None });
        let captures: Vec<(String, String)> = steps
            .iter()
            .filter_map(|s| match s {
                Step::Capture { name, note } => Some((name.clone(), note.clone())),
                _ => None,
            })
            .collect();
        if self.gpu.is_some() && self.options.wait_for_live_tests && self.marker_checked.elapsed().as_secs_f64() > 2.0 {
            // Pause the GPU work while a live test runs on the headset.
            self.marker_checked = Instant::now();
            if owner_testing() {
                if let Some(g) = &self.gpu {
                    let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
                }
                wait_while_owner_testing();
            }
        }
        if let (Some(g), Some(e)) = (&self.gpu, &self.eyes)
            && (!captures.is_empty() || frame.is_multiple_of(u64::from(self.options.render_every.max(1))))
        {
            let views = eye_views(&head_world, &self.eye_poses, self.fovs);
            let viewport = render_size(self.eye_size, scale, self.texture_size);
            let slot = self.report.rendered as usize % 3;
            if let Some(t) = self.timer.as_mut() {
                t.prepare(g, slot, &mut self.report.records, &mut self.timed);
            }
            let begun = Instant::now();
            let gpu_ref = Gpu { device: &g.device, queue: &g.queue, eye_format: FORMAT, optics: self.optics.as_ref(), adapter_name: &g.name, eye_texture_size: self.texture_size };
            let timestamps = match &self.timer {
                Some(t) => [Some(t.writes(slot, true)), Some(t.writes(slot, false))],
                None => [None, None],
            };
            let targets = EyeTargets { size: self.texture_size, viewport, views: [&e.views[0], &e.views[1]], array_view: g.multiview.then_some(&e.array), timestamps };
            let commands = app.render(&gpu_ref, targets, &views);
            let marks = app.pass_marks();
            let overlay = self.interface.render_marked(&gpu_ref, self.texture_size, viewport, [&e.views[0], &e.views[1]], &views, marks.as_deref());
            g.queue.submit(std::iter::once(commands).chain(overlay));
            let render = begun.elapsed().as_secs_f64() * 1e6;
            self.render_us.push(render);
            if let Some(t) = self.timer.as_mut() {
                t.finish(g, slot, record_index);
            }
            let r = &mut self.report.records[record_index];
            r.rendered = true;
            r.render_us = render;
            self.report.rendered += 1;
            self.last_viewport = Some(viewport);
            if let Some(dir) = &self.options.dir {
                for (name, note) in &captures {
                    let path = dir.join(format!("{name}.png"));
                    capture(g, e, viewport, &path)?;
                    if self.options.verbose {
                        println!("[{time:7.2} s] capture {}: {note}", path.display());
                    }
                    self.report.captures.push((path, note.clone()));
                }
            }
            if self.timer.is_none() {
                if !frame.is_multiple_of(30) {
                    let _ = g.device.poll(wgpu::PollType::Poll);
                } else {
                    let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
                }
            } else {
                let _ = g.device.poll(wgpu::PollType::Poll);
            }
        }
        if let Some(t) = self.timer.as_mut() {
            t.harvest(&mut self.report.records, &mut self.timed);
        }
        let mut newest = None;
        let holding = control.loading.as_ref().is_some_and(|l| l.hold_scale);
        for (record, ms) in self.timed.drain(..) {
            if !holding {
                self.scaler.measured(ms, self.report.records[record].scale);
            }
            newest = Some(ms);
        }
        app.frame_timing(newest, false);
        if !holding {
            self.scaler.end_frame(false);
        }
        self.frame += 1;
        self.report.frames = self.frame;
        self.report.seconds = time;
        if let Some(message) = steps.iter().find_map(|s| match s {
            Step::Fail(m) => Some(m.clone()),
            _ => None,
        }) {
            return Err(format!("at {time:.2} s: {message}"));
        }
        Ok(steps)
    }

    /// The eye images of the last rendered frame (the part rendered, from the top-left
    /// corner), RGBA8 sRGB rows top first: `which` 0 the left eye, 1 the right, 2 both side
    /// by side (left eye left). Waits for the GPU. `None` without a GPU or before the first
    /// rendered frame.
    pub fn read_eyes(&self, which: u32) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        let (Some(g), Some(e), Some(viewport)) = (&self.gpu, &self.eyes, self.last_viewport) else { return Ok(None) };
        let images = read_back(g, e, viewport)?;
        let (w, h) = viewport;
        Ok(Some(match which {
            0 | 1 => (w, h, images[which as usize].clone()),
            _ => {
                let mut both = Vec::with_capacity((w * 2 * h * 4) as usize);
                for y in 0..h as usize {
                    for image in &images {
                        both.extend_from_slice(&image[y * w as usize * 4..(y + 1) * w as usize * 4]);
                    }
                }
                (w * 2, h, both)
            }
        }))
    }

    /// Ends the run: waits for the GPU, collects the last measurements and returns the
    /// report.
    pub fn finish(mut self) -> OffscreenReport {
        if let Some(g) = &self.gpu {
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        }
        if let Some(t) = self.timer.as_mut() {
            t.harvest(&mut self.report.records, &mut self.timed);
        }
        self.report.update_us = TimeStats::of(&self.update_us);
        self.report.render_us = TimeStats::of(&self.render_us);
        self.report
    }
}

/// Runs `app` offscreen under `driver`, starting from `control`; see the
/// [module documentation](self).
pub fn run_offscreen<A: App, D: Driver<A>>(app: &mut A, driver: &mut D, mut control: Control, options: &OffscreenOptions) -> Result<OffscreenReport, String> {
    let mut runner = OffscreenRunner::new(app, options)?;
    loop {
        let scripted = driver.frame(runner.time(), app, &control);
        let steps = runner.step(app, &scripted, &mut control, &mut |time, app, control| {
            let steps = driver.after(time, app, control);
            (steps, driver.situation())
        })?;
        if steps.iter().any(|s| matches!(s, Step::Finish)) {
            let mut report = runner.finish();
            report.finished = true;
            return Ok(report);
        }
        if control.quit {
            let mut report = runner.finish();
            report.quit = true;
            return Ok(report);
        }
    }
}
