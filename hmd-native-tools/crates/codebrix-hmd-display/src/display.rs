//! The display: lease + DRM surface + device + frame loop.

use std::cell::Cell;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{Mat3, Quat};
use codebrix_hmd_core::{Fov, OrientationPredictor, PanelScanout, StereoOptics};

use crate::compositor::{CompositePass, Content, CopyCompositor, Warp};
use crate::distortion::{DistortionMethod, LensCompositor};
use crate::lease::OutputLease;
use crate::output::{ModeRequest, ModeTimings, OutputSelector};
use crate::pacing::{MIN_BLOCKED_WAIT, PanelTimeline, VblankClock};
use crate::surface::{self, DrmSurface};
use crate::timing::{self, FrameStats, GpuTimer, Recorder};
use crate::DisplayError;

/// Drives a wgpu future to completion on this thread. wgpu's native futures are ready
/// at once, so this never actually spins for long.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

/// How to open the display.
#[derive(Clone, Debug)]
pub struct DisplayOptions {
    /// Which RandR output to lease.
    pub output: OutputSelector,
    /// Which mode to drive; `None` uses the output's preferred (native) mode.
    pub mode: Option<ModeRequest>,
    /// The Vulkan display plane index for the surface.
    pub plane: u32,
    /// The format of the eye textures the application renders into.
    pub eye_format: wgpu::TextureFormat,
    /// The headset's lens optics. With optics, the compositing pass corrects the lens
    /// distortion (and can reproject); without, it copies each eye to its half of the panel.
    pub optics: Option<StereoOptics>,
    /// Size of each eye texture relative to the panel's half (only with `optics`: the copy
    /// pass needs exactly the half's size). The lens magnifies the centre of the image, so
    /// matching the panel's own resolution there takes more than 1: on the Odyssey about
    /// 1.7 (about 907 panel pixels per tangent unit at the lens centre, from its
    /// calibration, against roughly 545 eye-texture pixels per tangent unit at scale 1 for a
    /// field of view of about 105 by 111 degrees per eye). To save GPU time the runtime and
    /// hmd-demo default to 1.4.
    pub render_scale: f32,
    /// For a dynamic render scale (only with `optics`): the eye texture is made at this
    /// scale (when larger than `render_scale`), and [`HmdDisplay::set_render_scale`] chooses,
    /// frame by frame, how much of it (from the top-left corner) a frame renders into; the
    /// lens correction samples just that part. Changing the scale this way makes no texture.
    pub max_render_scale: Option<f32>,
    /// How the lens correction finds where to sample.
    pub distortion: DistortionMethod,
    /// Whether to reproject (turn the eye images by the head rotation between rendering
    /// and display). Needs an orientation source and a render orientation per frame;
    /// can be switched at run time with [`HmdDisplay::set_reprojection`].
    pub reprojection: bool,
    /// How the panel lights up (decides when each row's light leaves the panel).
    pub scanout: PanelScanout,
    /// Extra delay from scan-out to light, if the panel has one.
    pub photon_latency: Duration,
    /// When set, [`HmdDisplay::end_frame`] submits the application's rendering at once but
    /// waits until this long before the frame's vblank to sample the head orientation for
    /// reprojection and submit the compositing pass ("late latching"). `None` samples and
    /// submits at once.
    pub late_latch: Option<Duration>,
}

impl Default for DisplayOptions {
    fn default() -> Self {
        Self {
            output: OutputSelector::FirstNonDesktop,
            mode: None,
            plane: 0,
            eye_format: wgpu::TextureFormat::Rgba8UnormSrgb,
            optics: None,
            render_scale: 1.0,
            max_render_scale: None,
            distortion: DistortionMethod::PerPixel,
            reprojection: true,
            scanout: PanelScanout::Global,
            photon_latency: Duration::ZERO,
            late_latch: None,
        }
    }
}

/// Which eye.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eye {
    /// The left eye: array layer 0, left half of the panel.
    Left,
    /// The right eye: array layer 1, right half of the panel.
    Right,
}

impl Eye {
    /// Both eyes, left first.
    pub const BOTH: [Eye; 2] = [Eye::Left, Eye::Right];

    /// The eye's array layer in the eye texture.
    pub fn layer(self) -> u32 {
        match self {
            Eye::Left => 0,
            Eye::Right => 1,
        }
    }
}

/// What was opened, for reporting.
#[derive(Clone, Debug)]
pub struct DisplayInfo {
    /// The leased RandR output's name.
    pub output_name: String,
    /// The kernel connector id of the output.
    pub connector_id: u32,
    /// The leased RandR CRTC id.
    pub crtc: u32,
    /// The panel mode with its full timings.
    pub mode: ModeTimings,
    /// The refresh value (millihertz) the Vulkan driver matched for this mode.
    pub vulkan_refresh_millihertz: u32,
    /// Refresh values tried first that the driver did not offer.
    pub rejected_refresh_millihertz: Vec<u32>,
    /// The GPU adapter presenting to the panel.
    pub adapter: wgpu::AdapterInfo,
    /// Formats the surface offers.
    pub surface_formats: Vec<wgpu::TextureFormat>,
    /// The surface (swapchain) format in use.
    pub surface_format: wgpu::TextureFormat,
    /// The format the compositor writes (the surface format or its sRGB view).
    pub target_format: wgpu::TextureFormat,
    /// Present mode (always Fifo).
    pub present_mode: wgpu::PresentMode,
    /// Requested maximum frame latency.
    pub desired_maximum_frame_latency: u32,
    /// Whether the panel image itself can be read back (surface allows COPY_SRC).
    pub capture_supported: bool,
    /// Width of one eye texture (the panel half's width times the render scale).
    pub eye_width: u32,
    /// Height of one eye texture.
    pub eye_height: u32,
    /// The render scale the eye texture was made for (1 without lens optics): the largest a
    /// frame can use.
    pub render_scale: f32,
    /// Width and height of one eye's half of the panel.
    pub panel_eye_size: [u32; 2],
    /// The lens-correction method, or `None` for the plain copy pass.
    pub distortion: Option<DistortionMethod>,
    /// Format of the eye texture.
    pub eye_format: wgpu::TextureFormat,
    /// Whether the device has `Features::MULTIVIEW` enabled (with two views): a renderer may
    /// then draw both eyes in one multiview pass into [`Frame::eye_array_view`].
    pub multiview_enabled: bool,
    /// Whether GPU timestamps are measured.
    pub timestamps_enabled: bool,
}

/// One frame's render targets, from [`HmdDisplay::begin_frame`] to [`HmdDisplay::end_frame`].
pub struct Frame {
    index: u64,
    render_size: (u32, u32),
    render_scale: f32,
    eye_texture: wgpu::Texture,
    eye_array_view: wgpu::TextureView,
    eye_views: [wgpu::TextureView; 2],
    app_timestamps: Option<wgpu::QuerySet>,
    app_timestamps_used: Cell<bool>,
    target_vblank: Instant,
    display_time: Instant,
    eye_fov: Option<[Fov; 2]>,
    render_orientation: Cell<Option<Quat>>,
}

impl Frame {
    /// When the middle row of this frame is expected to light up (if it is finished in
    /// time): predict the head orientation for this moment when rendering.
    pub fn display_time(&self) -> Instant {
        self.display_time
    }

    /// The vertical blank at which this frame is expected to be latched.
    pub fn target_vblank(&self) -> Instant {
        self.target_vblank
    }

    /// The field of view each eye texture must cover, when the display has lens optics.
    pub fn eye_fov(&self, eye: Eye) -> Option<Fov> {
        self.eye_fov.map(|f| f[eye.layer() as usize])
    }

    /// Size of each eye texture (width, height).
    pub fn eye_size(&self) -> (u32, u32) {
        (self.eye_texture.width(), self.eye_texture.height())
    }

    /// The part of each eye texture (from its top-left corner) this frame is to be rendered
    /// into: the whole texture unless a smaller render scale was set
    /// ([`HmdDisplay::set_render_scale`]). Set each eye pass's viewport to it.
    pub fn render_size(&self) -> (u32, u32) {
        self.render_size
    }

    /// The render scale of this frame (eye image size relative to the panel half).
    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    /// Tells the display which head orientation (head frame to world) the eye images were
    /// rendered for. Needed for reprojection.
    pub fn set_render_orientation(&self, orientation: Quat) {
        self.render_orientation.set(Some(orientation));
    }

    /// The frame's sequence number, starting at 0.
    pub fn index(&self) -> u64 {
        self.index
    }

    /// The eye texture: a 2D texture with two array layers (left = 0, right = 1).
    pub fn eye_texture(&self) -> &wgpu::Texture {
        &self.eye_texture
    }

    /// A 2D-array view of both eye layers (for multiview rendering).
    pub fn eye_array_view(&self) -> &wgpu::TextureView {
        &self.eye_array_view
    }

    /// A 2D view of one eye's layer, usable as a render pass color attachment.
    pub fn eye_view(&self, eye: Eye) -> &wgpu::TextureView {
        &self.eye_views[eye.layer() as usize]
    }

    /// Timestamp writes that let the library measure the GPU time of the application's eye
    /// rendering: pass `begin = true` on the first render pass of the frame and `end = true`
    /// on the last (both on a single pass). `None` when the GPU has no timestamp queries.
    pub fn app_timestamp_writes(&self, begin: bool, end: bool) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let set = self.app_timestamps.as_ref()?;
        self.app_timestamps_used.set(true);
        Some(wgpu::RenderPassTimestampWrites {
            query_set: set,
            beginning_of_pass_write_index: begin.then_some(timing::BEGIN),
            end_of_pass_write_index: end.then_some(timing::END),
        })
    }
}

/// A captured panel image: exactly what was presented for one frame.
#[derive(Clone, Debug)]
pub struct Capture {
    /// Frame index the image belongs to.
    pub frame_index: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Pixel format of `pixels` (the surface format: 4 bytes per pixel).
    pub format: wgpu::TextureFormat,
    /// Tightly packed rows, 4 bytes per pixel, top row first.
    pub pixels: Vec<u8>,
}

/// The headset's panel, owned: the RandR lease, the DRM surface, the GPU device, the eye
/// texture and the compositing pass.
///
/// An application renders into the eye texture handed out by [`begin_frame`](Self::begin_frame)
/// and returns the frame with [`end_frame`](Self::end_frame), which composites and presents.
/// Dropping the display stops presenting and gives the output back to the X server.
pub struct HmdDisplay {
    // `gpu` drops before `lease`: the surface (and its wgpu instance) must be gone before the
    // lease that owns the DRM file descriptor is freed. Both are `Some` until `close`/drop.
    gpu: Option<Gpu>,
    lease: Option<OutputLease>,
    info: DisplayInfo,
    frame_index: u64,
    opened_at: Instant,
    /// The time the first present (the mode set) took in [`HmdDisplay::open`].
    mode_set: Option<Duration>,
    last_present: Option<Instant>,
    recorder: Recorder,
    capture_request: bool,
    capture: Option<Capture>,
    clock: VblankClock,
    timeline: PanelTimeline,
    optics: Option<StereoOptics>,
    source: Option<Arc<dyn OrientationPredictor>>,
    reprojection: bool,
    late_latch: Option<Duration>,
    /// The render scale of the frames handed out next (at most `info.render_scale`).
    scale_now: f32,
}

/// Everything GPU-side. Field order is drop order: resources before the device, the
/// device before the surface, the surface before its instance (inside `DrmSurface`).
struct Gpu {
    pending: Option<wgpu::SurfaceTexture>,
    compositor: Box<dyn CompositePass>,
    timer: Option<GpuTimer>,
    eye_views: [wgpu::TextureView; 2],
    eye_array_view: wgpu::TextureView,
    eye_texture: wgpu::Texture,
    config: wgpu::SurfaceConfiguration,
    queue: wgpu::Queue,
    device: wgpu::Device,
    adapter: wgpu::Adapter,
    drm: DrmSurface,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // Discard an acquired but unpresented image and let the GPU finish before teardown.
        self.pending = None;
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

impl HmdDisplay {
    /// Leases the output, creates the DRM surface at the panel's mode, opens the GPU device
    /// and configures the surface (Fifo, maximum frame latency 1).
    pub fn open(options: &DisplayOptions) -> Result<Self, DisplayError> {
        let lease = OutputLease::create(&options.output, options.mode.as_ref())?;
        let mode = lease.mode().clone();
        if mode.width % 2 != 0 {
            return Err(DisplayError::ModeNotFound(format!("panel width {} is not even", mode.width)));
        }
        let drm = surface::create(&lease, options.plane)?;

        let adapter = block_on(drm.instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&drm.surface),
        }))
        .map_err(|e| DisplayError::Adapter(e.to_string()))?;

        let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::MULTIVIEW;
        let features = adapter.features() & wanted;
        let mut limits = wgpu::Limits::default();
        if features.contains(wgpu::Features::MULTIVIEW) {
            limits.max_multiview_view_count = adapter.limits().max_multiview_view_count.min(2);
        }
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("codebrix-hmd-display"),
            required_features: features,
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| DisplayError::Device(e.to_string()))?;

        let caps = drm.surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| DisplayError::SurfaceConfig("the surface offers no formats".into()))?;
        // The eye textures hold sRGB-encoded colour, so the compositor writes through an
        // sRGB view; that keeps the copy bit-exact whatever the swapchain format is.
        let target_format = surface_format.add_srgb_suffix();
        let view_formats = if target_format == surface_format { vec![] } else { vec![target_format] };
        if !caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            return Err(DisplayError::SurfaceConfig("the surface does not offer Fifo".into()));
        }
        let capture_supported = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        if capture_supported {
            usage |= wgpu::TextureUsages::COPY_SRC;
        }
        let config = wgpu::SurfaceConfiguration {
            usage,
            format: surface_format,
            width: mode.width,
            height: mode.height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Opaque),
            view_formats,
        };
        drm.surface.configure(&device, &config);

        let panel_eye_size = [mode.width / 2, mode.height];
        let render_scale = match (&options.optics, options.max_render_scale) {
            (None, _) => 1.0,
            (Some(_), Some(max)) => max.max(options.render_scale),
            (Some(_), None) => options.render_scale,
        };
        let first_scale = if options.optics.is_some() { options.render_scale.min(render_scale) } else { 1.0 };
        let (eye_width, eye_height) = eye_size(&device, panel_eye_size, render_scale)?;
        let (eye_texture, eye_array_view, eye_views) =
            eye_targets(&device, options.eye_format, eye_width, eye_height);
        let compositor = make_compositor(
            &device,
            &eye_array_view,
            target_format,
            [mode.width, mode.height],
            options.optics.as_ref(),
            options.distortion,
        );
        let timer = features
            .contains(wgpu::Features::TIMESTAMP_QUERY)
            .then(|| GpuTimer::new(&device, &queue, 4));

        let info = DisplayInfo {
            output_name: lease.output().name.clone(),
            connector_id: lease.connector_id(),
            crtc: lease.crtc(),
            mode,
            vulkan_refresh_millihertz: drm.refresh_millihertz,
            rejected_refresh_millihertz: drm.rejected.iter().map(|(r, _)| *r).collect(),
            adapter: adapter.get_info(),
            surface_formats: caps.formats.clone(),
            surface_format,
            target_format,
            present_mode: config.present_mode,
            desired_maximum_frame_latency: config.desired_maximum_frame_latency,
            capture_supported,
            eye_width,
            eye_height,
            render_scale,
            panel_eye_size,
            distortion: options.optics.as_ref().map(|_| options.distortion),
            eye_format: options.eye_format,
            multiview_enabled: features.contains(wgpu::Features::MULTIVIEW),
            timestamps_enabled: timer.is_some(),
        };
        let clock = VblankClock::new(Duration::from_secs_f64(1.0 / info.mode.refresh_hz().max(1.0)));
        let timeline = PanelTimeline::new(&info.mode, options.scanout, options.photon_latency);
        // The output's mode is set by its first present. Observed on the development laptop
        // (Intel UHD 770, the headset on HDMI): that one present took 1.33 s, the frames after
        // it 0.1 to 3.5 ms. It is made here, with a black frame, so that the time is spent
        // while the display opens: an application's frame loop then gets frames at the
        // refresh rate from its first (when the loop's own first frame set the mode instead,
        // that frame came 1.35 s after the loop began, and the loop's clock jumped by that
        // much between its first and second frames).
        let mode_set_started = Instant::now();
        let mode_set = match drm.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                let view = t.texture.create_view(&wgpu::TextureViewDescriptor::default());
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-display mode set") });
                {
                    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("codebrix-hmd-display mode set (black)"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }
                queue.submit([encoder.finish()]);
                t.present();
                Some(mode_set_started.elapsed())
            }
            // (Not now: the frame loop's first frame sets the mode instead.)
            _ => None,
        };
        Ok(Self {
            clock,
            timeline,
            optics: options.optics.clone(),
            source: None,
            reprojection: options.reprojection,
            late_latch: options.late_latch,
            scale_now: first_scale,
            gpu: Some(Gpu {
                pending: None,
                compositor,
                timer,
                eye_views,
                eye_array_view,
                eye_texture,
                config,
                queue,
                device,
                adapter,
                drm,
            }),
            lease: Some(lease),
            info,
            frame_index: 0,
            opened_at: Instant::now(),
            last_present: None,
            recorder: Recorder::default(),
            capture_request: false,
            capture: None,
            mode_set,
        })
    }

    /// How long the black frame that set the output's mode took while the display opened (None:
    /// it could not be presented then; the first frame sets the mode).
    pub fn mode_set_time(&self) -> Option<Duration> {
        self.mode_set
    }

    fn gpu(&self) -> &Gpu {
        self.gpu.as_ref().expect("the GPU state lives until the display is closed or dropped")
    }

    /// What was opened.
    pub fn info(&self) -> &DisplayInfo {
        &self.info
    }

    /// The GPU device; create pipelines and resources for eye rendering with it.
    pub fn device(&self) -> &wgpu::Device {
        &self.gpu().device
    }

    /// The queue that frames are submitted on.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.gpu().queue
    }

    /// The adapter (GPU) the device was created on.
    pub fn adapter(&self) -> &wgpu::Adapter {
        &self.gpu().adapter
    }

    /// The lens optics the display was opened with.
    pub fn optics(&self) -> Option<&StereoOptics> {
        self.optics.as_ref()
    }

    /// Sets where [`end_frame`](Self::end_frame) gets the newest head orientation for
    /// reprojection (normally the tracking service's handle).
    pub fn set_orientation_source(&mut self, source: Option<Arc<dyn OrientationPredictor>>) {
        self.source = source;
    }

    /// Switches reprojection on or off.
    pub fn set_reprojection(&mut self, on: bool) {
        self.reprojection = on;
    }

    /// Whether reprojection is on.
    pub fn reprojection(&self) -> bool {
        self.reprojection
    }

    /// Changes the render scale and lens-correction method (only with lens optics):
    /// waits for the GPU, then replaces the eye texture and the compositing pass. Frames
    /// handed out afterwards have the new eye size. Must not be called between
    /// [`begin_frame`](Self::begin_frame) and [`end_frame`](Self::end_frame).
    pub fn set_render_setup(&mut self, render_scale: f32, method: DistortionMethod) -> Result<(), DisplayError> {
        if self.optics.is_none() {
            return Err(DisplayError::SurfaceConfig("the render scale can only change with lens optics".into()));
        }
        let target_format = self.info.target_format;
        let eye_format = self.info.eye_format;
        let target_size = [self.info.mode.width, self.info.mode.height];
        let gpu = self.gpu.as_mut().expect("the GPU state lives until the display is closed or dropped");
        if gpu.pending.is_some() {
            return Err(DisplayError::FrameOrder("set_render_setup called inside a frame".into()));
        }
        let (w, h) = eye_size(&gpu.device, self.info.panel_eye_size, render_scale)?;
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let (texture, array_view, views) = eye_targets(&gpu.device, eye_format, w, h);
        gpu.compositor =
            make_compositor(&gpu.device, &array_view, target_format, target_size, self.optics.as_ref(), method);
        gpu.eye_texture = texture;
        gpu.eye_array_view = array_view;
        gpu.eye_views = views;
        self.info.eye_width = w;
        self.info.eye_height = h;
        self.info.render_scale = render_scale;
        self.info.distortion = Some(method);
        self.scale_now = render_scale;
        Ok(())
    }

    /// Sets the render scale of the frames handed out from now on, without making any
    /// texture: a frame renders into the top-left part of the eye texture of this scale
    /// ([`Frame::render_size`]), and the lens correction samples that part. Clamped to
    /// between 0.25 and the scale the eye texture was made for
    /// ([`DisplayInfo::render_scale`]; see [`DisplayOptions::max_render_scale`]). Returns
    /// the scale set. Without lens optics the scale stays 1.
    pub fn set_render_scale(&mut self, scale: f32) -> f32 {
        if self.optics.is_some() && scale.is_finite() {
            self.scale_now = scale.clamp(0.25, self.info.render_scale);
        }
        self.scale_now
    }

    /// The render scale of the frames handed out next.
    pub fn render_scale(&self) -> f32 {
        self.scale_now
    }

    /// The eye render size for the current render scale (at most the eye texture's size).
    fn render_size_now(&self) -> (u32, u32) {
        if self.scale_now >= self.info.render_scale {
            return (self.info.eye_width, self.info.eye_height);
        }
        let side = |v: u32, limit: u32| ((v as f32 * self.scale_now).round() as u32).clamp(16, limit);
        (side(self.info.panel_eye_size[0], self.info.eye_width), side(self.info.panel_eye_size[1], self.info.eye_height))
    }

    /// The estimated refresh period and how many vblank-released waits the vblank estimate
    /// is based on.
    pub fn vblank_estimate(&self) -> (Duration, u64) {
        (self.clock.period(), self.clock.observations())
    }

    /// Waits until a panel image is free (this is where Fifo paces the loop to the panel's
    /// refresh) and hands out the eye render targets for the next frame.
    pub fn begin_frame(&mut self) -> Result<Frame, DisplayError> {
        let gpu = self.gpu.as_mut().expect("the GPU state lives until the display is closed or dropped");
        if gpu.pending.is_some() {
            return Err(DisplayError::FrameOrder("begin_frame called twice without end_frame".into()));
        }
        let start = Instant::now();
        let mut reconfigured = false;
        let mut timeouts = 0;
        let texture = loop {
            match gpu.drm.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => break t,
                wgpu::CurrentSurfaceTexture::Timeout if timeouts < 3 => timeouts += 1,
                wgpu::CurrentSurfaceTexture::Outdated if !reconfigured => {
                    gpu.drm.surface.configure(&gpu.device, &gpu.config);
                    reconfigured = true;
                }
                other => return Err(DisplayError::Acquire(format!("{other:?}"))),
            }
        };
        let acquired = Instant::now();
        let waited = acquired - start;
        self.recorder.acquire_wait_ms.push(timing::ms(waited));
        if waited >= MIN_BLOCKED_WAIT {
            self.clock.observe(acquired);
        }
        // The image is latched at the first vblank after the frame is finished; assume the
        // frame takes at least a millisecond.
        let target_vblank = self.clock.next_after(acquired + Duration::from_millis(1));
        let display_time = self.timeline.middle(target_vblank);
        let render_size = self.render_size_now();
        let render_scale = self.scale_now;
        let gpu = self.gpu.as_mut().expect("the GPU state lives until the display is closed or dropped");
        let mut app_timestamps = None;
        if let Some(timer) = gpu.timer.as_mut() {
            let slot = timer.slot_for(self.frame_index);
            timer.prepare(&gpu.device, slot, &mut self.recorder);
            app_timestamps = Some(timer.app_set(slot).clone());
        }
        gpu.pending = Some(texture);
        Ok(Frame {
            index: self.frame_index,
            render_size,
            render_scale,
            eye_texture: gpu.eye_texture.clone(),
            eye_array_view: gpu.eye_array_view.clone(),
            eye_views: gpu.eye_views.clone(),
            app_timestamps,
            app_timestamps_used: Cell::new(false),
            target_vblank,
            display_time,
            eye_fov: self.optics.as_ref().map(|o| [o.eyes[0].fov, o.eyes[1].fov]),
            render_orientation: Cell::new(None),
        })
    }

    /// The GPU time still needed after `end_frame` starts its composite, as an estimate
    /// from the newest measurements.
    fn composite_budget(&self) -> Duration {
        let last = |v: &[f64]| v.last().copied();
        let mut ms = last(&self.recorder.gpu_composite_ms).unwrap_or(2.0) + 1.0;
        if self.late_latch.is_none() {
            ms += last(&self.recorder.gpu_app_ms).unwrap_or(2.0);
        }
        Duration::from_secs_f64(ms / 1000.0)
    }

    /// The reprojection for a frame rendered at `render` and latched at `vblank`.
    fn warp_for(&mut self, render: Option<Quat>, vblank: Instant) -> Warp {
        let (Some(render), Some(source), true) = (render, self.source.as_ref(), self.reprojection) else {
            return Warp::IDENTITY;
        };
        let (top, bottom) = self.timeline.rows(vblank);
        let (Some(q_top), Some(q_bottom)) = (source.predict_orientation(top), source.predict_orientation(bottom)) else {
            return Warp::IDENTITY;
        };
        let middle = q_top.slerp(q_bottom, 0.5);
        self.recorder.warp_degrees.push(f64::from(render.angle_between(middle).to_degrees()));
        let eye_rotation = |eye: usize| {
            self.optics.as_ref().map_or(Quat::IDENTITY, |o| o.eyes[eye].pose_in_head.orientation)
        };
        let inverse_render = render.inverse();
        let rotation = |eye: usize, now: Quat| {
            let e = eye_rotation(eye);
            Mat3::from_quat((e.inverse() * inverse_render * now * e).normalize())
        };
        Warp { eyes: [0, 1].map(|eye| [rotation(eye, q_top), rotation(eye, q_bottom)]) }
    }

    /// Submits the application's command buffers, runs the compositing pass into the panel
    /// image and presents it.
    pub fn end_frame(
        &mut self,
        frame: Frame,
        app_commands: impl IntoIterator<Item = wgpu::CommandBuffer>,
    ) -> Result<(), DisplayError> {
        if frame.index != self.frame_index {
            return Err(DisplayError::FrameOrder(format!(
                "end_frame got frame {} but frame {} is open",
                frame.index, self.frame_index
            )));
        }
        let target_format = self.info.target_format;
        let take_capture = std::mem::take(&mut self.capture_request);
        let texture = self
            .gpu
            .as_mut()
            .expect("the GPU state lives until the display is closed or dropped")
            .pending
            .take()
            .ok_or_else(|| DisplayError::FrameOrder("end_frame without begin_frame".into()))?;
        // The application's rendering goes to the GPU at once.
        self.gpu().queue.submit(app_commands);
        if let Some(margin) = self.late_latch
            && let Some(wake) = frame.target_vblank.checked_sub(margin)
        {
            let now = Instant::now();
            if wake > now {
                std::thread::sleep(wake - now);
            }
        }
        // The vblank this image can still make: the planned one, or a later one if the frame
        // is late.
        let now = Instant::now();
        let earliest = now + self.composite_budget();
        let mut vblank = frame.target_vblank;
        if vblank < earliest {
            self.recorder.retargeted_frames += 1;
            while vblank < earliest {
                vblank = self.clock.later(vblank, 1);
            }
        }
        let warp = self.warp_for(frame.render_orientation.get(), vblank);
        self.recorder
            .composite_horizon_ms
            .push(timing::ms(self.timeline.middle(vblank).saturating_duration_since(Instant::now())));
        let gpu = self.gpu.as_mut().expect("the GPU state lives until the display is closed or dropped");
        let content = Content { size: [frame.render_size.0, frame.render_size.1], texture: [self.info.eye_width, self.info.eye_height] };
        gpu.compositor.update(&gpu.queue, &warp, content);
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("codebrix-hmd-display panel"),
            format: Some(target_format),
            ..Default::default()
        });
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("codebrix-hmd-display composite"),
        });
        let slot = gpu.timer.as_ref().map(|t| t.slot_for(self.frame_index));
        let writes = gpu.timer.as_ref().zip(slot).map(|(t, s)| wgpu::RenderPassTimestampWrites {
            query_set: t.composite_set(s),
            beginning_of_pass_write_index: Some(timing::BEGIN),
            end_of_pass_write_index: Some(timing::END),
        });
        gpu.compositor.encode(&mut encoder, &target, writes);
        if let (Some(timer), Some(slot)) = (gpu.timer.as_mut(), slot) {
            timer.encode_resolve(&mut encoder, slot, frame.app_timestamps_used.get(), frame.render_scale);
        }
        let capture = take_capture.then(|| gpu.encode_capture(&mut encoder, &texture.texture));
        gpu.queue.submit([encoder.finish()]);
        if let (Some(timer), Some(slot)) = (gpu.timer.as_mut(), slot) {
            timer.start_readback(slot);
        }
        drop(frame);
        texture.present();

        let now = Instant::now();
        match self.last_present.replace(now) {
            Some(previous) => self.recorder.present_intervals_ms.push(timing::ms(now - previous)),
            None => self.recorder.first_present_ms = Some(timing::ms(now - self.opened_at)),
        }
        self.recorder.frames_presented += 1;
        if let Some((buffer, padded_row)) = capture {
            self.capture = gpu.finish_capture(buffer, padded_row, self.frame_index);
        }
        self.frame_index += 1;
        let _ = gpu.device.poll(wgpu::PollType::Poll);
        if let Some(timer) = gpu.timer.as_mut() {
            timer.harvest(&mut self.recorder);
        }
        Ok(())
    }

    /// Asks for the next presented panel image to be copied back to the CPU (see
    /// [`take_capture`](Self::take_capture)). Returns `false` if the surface does not allow it.
    /// The copy and the wait for it cost that one frame its timing.
    pub fn request_capture(&mut self) -> bool {
        self.capture_request = self.info.capture_supported;
        self.capture_request
    }

    /// The panel image captured after [`request_capture`](Self::request_capture), if any.
    pub fn take_capture(&mut self) -> Option<Capture> {
        self.capture.take()
    }

    /// Frame statistics over all frames, leaving out the first `skip_first` samples of each
    /// series (the first frames include the mode set and pipeline warm-up).
    pub fn stats(&self, skip_first: usize) -> FrameStats {
        self.recorder.stats(1000.0 / self.info.mode.refresh_hz(), skip_first)
    }

    /// Frame statistics over the newest `frames` samples of each series only.
    pub fn recent_stats(&self, frames: usize) -> FrameStats {
        self.recorder.recent_stats(1000.0 / self.info.mode.refresh_hz(), frames)
    }

    /// Every present interval so far, in milliseconds, oldest first (interval `i` ends with
    /// the present of frame `i + 1`).
    pub fn present_intervals_ms(&self) -> &[f64] {
        &self.recorder.present_intervals_ms
    }

    /// Every measured GPU time of the application's eye rendering so far, in milliseconds,
    /// oldest first (they arrive a few frames after their frame), with the render scale of
    /// each one's frame (the same length).
    pub fn gpu_app_samples(&self) -> (&[f64], &[f32]) {
        (&self.recorder.gpu_app_ms, &self.recorder.gpu_app_scale)
    }

    /// Every measured GPU time of the lens correction (the composite pass) so far, in
    /// milliseconds, oldest first (they arrive a few frames after their frame).
    pub fn gpu_composite_samples(&self) -> &[f64] {
        &self.recorder.gpu_composite_ms
    }

    /// Whether the lease's DRM file descriptor is still open in this process. It must stay
    /// open while the display exists; this lets a caller verify that nothing closed it.
    pub fn lease_fd_is_open(&self) -> bool {
        self.lease.as_ref().is_some_and(OutputLease::fd_is_open_drm_device)
    }

    /// Stops presenting, waits for the GPU, drops the surface and gives the output back to
    /// the X server, reporting any error from freeing the lease (dropping the display does
    /// the same, but can only print such an error on stderr).
    pub fn close(mut self) -> Result<(), DisplayError> {
        self.gpu = None;
        match self.lease.take() {
            Some(mut lease) => lease.release(),
            None => Ok(()),
        }
    }
}

/// The eye texture size for a render scale, checked against the GPU's limits.
fn eye_size(device: &wgpu::Device, panel_eye_size: [u32; 2], render_scale: f32) -> Result<(u32, u32), DisplayError> {
    if !(0.25..=4.0).contains(&render_scale) {
        return Err(DisplayError::SurfaceConfig(format!("render scale {render_scale} is outside 0.25 ..= 4")));
    }
    let scaled = |v: u32| ((v as f32 * render_scale).round() as u32).max(1);
    let (w, h) = (scaled(panel_eye_size[0]), scaled(panel_eye_size[1]));
    let max_side = device.limits().max_texture_dimension_2d;
    if w > max_side || h > max_side {
        return Err(DisplayError::SurfaceConfig(format!("eye texture {w}x{h} exceeds the GPU's limit of {max_side}")));
    }
    Ok((w, h))
}

/// The two-layer eye texture with its array view and one view per eye.
fn eye_targets(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView, [wgpu::TextureView; 2]) {
    let eye_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("codebrix-hmd-display eyes"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let eye_array_view = eye_texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("codebrix-hmd-display eyes (array)"),
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let eye_views = Eye::BOTH.map(|eye| {
        eye_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some(match eye {
                Eye::Left => "codebrix-hmd-display left eye",
                Eye::Right => "codebrix-hmd-display right eye",
            }),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: eye.layer(),
            array_layer_count: Some(1),
            ..Default::default()
        })
    });
    (eye_texture, eye_array_view, eye_views)
}

/// The lens-correction pass when there are optics, the copy pass otherwise.
fn make_compositor(
    device: &wgpu::Device,
    eye_array_view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    target_size: [u32; 2],
    optics: Option<&StereoOptics>,
    method: DistortionMethod,
) -> Box<dyn CompositePass> {
    match optics {
        Some(optics) => {
            Box::new(LensCompositor::new(device, eye_array_view, target_format, target_size, optics, method))
        }
        None => Box::new(CopyCompositor::new(device, eye_array_view, target_format)),
    }
}

impl Gpu {
    fn encode_capture(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) -> (wgpu::Buffer, u32) {
        let (w, h) = (self.config.width, self.config.height);
        let padded_row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("codebrix-hmd-display capture"),
            size: u64::from(padded_row) * u64::from(h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        (buffer, padded_row)
    }

    fn finish_capture(&self, buffer: wgpu::Buffer, padded_row: u32, frame_index: u64) -> Option<Capture> {
        let (w, h) = (self.config.width, self.config.height);
        buffer.map_async(wgpu::MapMode::Read, .., |_| {});
        if self.device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
            return None;
        }
        let pixels = {
            let data = buffer.get_mapped_range(..);
            data.chunks(padded_row as usize)
                .take(h as usize)
                .flat_map(|row| &row[..(w * 4) as usize])
                .copied()
                .collect()
        };
        buffer.unmap();
        Some(Capture {
            frame_index,
            width: w,
            height: h,
            format: self.config.format,
            pixels,
        })
    }

}
