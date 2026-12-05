//! The wave field: a 2D grid of water heights stepped on the GPU by the wave equation
//! (`WaveField`, crate-internal: the scene owns its fields and names them by
//! [`crate::WaveFieldId`]), with the public [`WaveFieldOptions`], [`WaveEdge`], [`WaveDrop`],
//! [`WaveWake`], [`WaveStir`] and [`WaveFieldInfo`]. The arithmetic is in `wave_math.rs` (the CPU
//! twin, also public as [`crate::CpuWaveField`]), the shader in `wave_field.wgsl` (the browser
//! version's, unchanged).
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why:
//! - The clock: the browser's `update(frame, delta)` takes a canvas frame's delta; here
//!   [`WaveField::prepare`] takes the SCENE TIME and works out the advance since its last call
//!   itself (the native side owns time, as for particle systems): the first call and a call at
//!   the same time again step nothing (a paused clock freezes the water), a time that goes back
//!   (a seek) steps nothing and keeps the water as it is. Planning (CPU, uniforms written) and
//!   recording ([`WaveField::record`], compute passes into the frame's encoder before the eye
//!   passes) are two calls, so the scene can record every frame's compute work in one place and
//!   time it.
//! - The field is made from raw wgpu (`wgpu::Device`, `wgpu::Queue`) instead of the browser's
//!   graphics context and its wrapper types; the picture is handed out as a plain
//!   `wgpu::TextureView` ([`WaveField::surface_view`]).
//! - A reset clears the height buffers in the next recorded frame work instead of in a caller's
//!   frame.
//! - Stirring takes the pointer's number and its point in field units (press, move, release)
//!   instead of a canvas pointer event: in VR the pointer is a controller's ray, and which button
//!   stirs is the caller's choice.
//! - The limits the browser keeps as `WaveField::MAX_DROPS_PER_UPDATE`, `MAX_WAKES` and
//!   `GRID_RANGE` are the public constants [`MAX_WAVE_DROPS_PER_UPDATE`], [`MAX_WAVE_WAKES`] and
//!   [`WAVE_GRID_RANGE`] (the GPU type itself is not public).

use glam::Vec2;

use crate::error::GraphicsError;
use crate::water::wave_mask::WaveMask;
use crate::water::wave_math::{PARAMS_SIZE, UpdatePlan, WaveCore};
use crate::water::wave_rain::WaveRain;

/// The wave shader's workgroup size on each axis (8 x 8 cells per workgroup).
const WORKGROUP: u32 = 8;

/// The most drops pressed by one frame's update (queued drops and rain together); more wait for
/// the next. The queue holds at most twice as many; drops beyond it are discarded.
pub const MAX_WAVE_DROPS_PER_UPDATE: usize = 32;
/// The number of wake slots of a wave field; stirring uses the last.
pub const MAX_WAVE_WAKES: usize = 8;
/// The smallest and largest number of cells on a side of a wave field.
pub const WAVE_GRID_RANGE: (u32, u32) = (8, 2048);

/// What a wave field's edges do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WaveEdge {
    /// A wall: waves bounce back with the same sign (the missing neighbour of an edge cell is the
    /// cell itself). The default.
    #[default]
    Reflect,
    /// Open water: a band of `width` cells along every edge damps waves away (a sponge), so
    /// little comes back (a few per cent of the energy). 12 is a good width; it is kept between 1
    /// and half the smaller side of the grid.
    Absorb {
        /// The band's width in cells.
        width: u32,
    },
    /// The field repeats: what leaves on one side comes in on the other (a tile of open water).
    Wrap,
}

impl WaveEdge {
    /// [`WaveEdge::Absorb`] with the recommended band of 12 cells.
    pub const ABSORB: WaveEdge = WaveEdge::Absorb { width: 12 };
}

/// The settings of a wave field ([`crate::Scene::create_wave_field`]). The grid (`columns`, `rows`), `size` and the
/// rates are fixed when the field is made; speed, damping and the edge may change later
/// (the field's wave speed, damping and edge commands).
#[derive(Clone, Debug, PartialEq)]
pub struct WaveFieldOptions {
    /// Cells across, 8 to 2048. Default 256.
    pub columns: u32,
    /// Cells down, 8 to 2048. Default 256.
    pub rows: u32,
    /// The field's extent in field units - the scene units of whatever shows it (x across, y
    /// down the rows; on a water surface y runs along +Z). Default (10, 10).
    pub size: Vec2,
    /// How fast waves travel, field units per second. Default 1.
    pub wave_speed: f32,
    /// The fraction of a wave's height left after ONE SECOND, 0 to 1 (1: no damping). Default
    /// 0.6.
    pub damping: f32,
    /// What the edges do. Default [`WaveEdge::Reflect`].
    pub edge: WaveEdge,
    /// The simulation rate in CLOCK seconds (steps per second of the scene time, whatever the
    /// display's rate): 1 to 2000. Default 120.
    pub steps_per_second: f32,
    /// The most steps one frame runs (1 to 64): the clock time of a longer frame beyond it is
    /// dropped, so a stalled frame does not run a minute of water at once. Default 8.
    pub max_steps_per_frame: u32,
    /// The label of the field's buffers and texture (for debugging tools).
    pub label: Option<String>,
}

impl Default for WaveFieldOptions {
    fn default() -> WaveFieldOptions {
        WaveFieldOptions { columns: 256, rows: 256, size: Vec2::new(10.0, 10.0), wave_speed: 1.0, damping: 0.6, edge: WaveEdge::Reflect, steps_per_second: 120.0, max_steps_per_frame: 8, label: None }
    }
}

/// A drop pressed into the field once, at the next update that steps: a Gaussian
/// dent `depth * exp(-(d / radius)^2)` at `position`, whose volume is `depth * pi * radius^2`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveDrop {
    /// Where, in field units, (0, 0) at the field's first corner (column 0, row 0).
    pub position: Vec2,
    /// The Gaussian's radius, field units. Default 0.08.
    pub radius: f32,
    /// How far it presses down, field (height) units; negative raises. Default 0.02.
    pub depth: f32,
}

impl Default for WaveDrop {
    fn default() -> WaveDrop {
        WaveDrop { position: Vec2::ZERO, radius: 0.08, depth: 0.02 }
    }
}

impl WaveDrop {
    /// The default drop at `position` (field units).
    pub fn at(position: Vec2) -> WaveDrop {
        WaveDrop { position, ..WaveDrop::default() }
    }
}

/// Something MOVING through the water: every update that steps presses a trough
/// along the path it travelled since the last one, so a moving point leaves a continuous wake;
/// optionally it bobs, rocking the water under it. The trough along the path is `strength` deep
/// with a Gaussian cross-section of `radius`, the same whatever the frame rate (the path is pressed
/// piece by piece, and the pieces add up exactly); the faster it moves, the more water it pushes
/// per second. A wake that does not move (and does not bob) presses nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveWake {
    /// Where it is now, field units.
    pub position: Vec2,
    /// The trough's radius, field units. Default 0.15.
    pub radius: f32,
    /// The trough's depth along the path, field units. Default 0.05.
    pub strength: f32,
    /// The height of its own up-and-down, field units (0: none). Default 0.
    pub bob: f32,
    /// Bobs per second (of the field's simulated time, so a paused clock stops it). Default 1.2.
    pub bob_rate: f32,
}

impl Default for WaveWake {
    fn default() -> WaveWake {
        WaveWake { position: Vec2::ZERO, radius: 0.15, strength: 0.05, bob: 0.0, bob_rate: 1.2 }
    }
}

impl WaveWake {
    /// The default wake at `position` (field units).
    pub fn at(position: Vec2) -> WaveWake {
        WaveWake { position, ..WaveWake::default() }
    }
}

/// How a pointer (in VR a controller's ray on the water) stirs a field through the stirring
/// commands (press, move, release).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveStir {
    /// Pressed where the pointer goes down. Default radius 0.1, depth 0.04.
    pub drop: WaveDrop,
    /// Follows the pointer while it is down (its position is the pointer's). Default strength 0.08.
    pub wake: WaveWake,
}

impl Default for WaveStir {
    fn default() -> WaveStir {
        WaveStir { drop: WaveDrop { radius: 0.1, depth: 0.04, ..WaveDrop::default() }, wake: WaveWake { strength: 0.08, ..WaveWake::default() } }
    }
}

/// What a wave field has done, as of its last frame (a snapshot for read-outs and tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveFieldInfo {
    /// Cells across.
    pub columns: u32,
    /// Cells down.
    pub rows: u32,
    /// The field's extent in field units.
    pub size: Vec2,
    /// The size of one cell in field units (`size / (columns, rows)`).
    pub cell_size: Vec2,
    /// The simulated seconds since creation or the last reset (the steps taken times the step).
    pub simulated_time: f64,
    /// The steps taken since creation or the last reset.
    pub steps_taken: u64,
    /// The steps the last frame ran (0 for a frame that did not step).
    pub last_step_count: u32,
}

/// The clock seconds a frame at `scene_time` steps over: the advance since the last frame's time
/// (`last`, then set to this one); 0 for the first frame, negative for a time that went back (a
/// seek: the plan then steps nothing). Takes the place of the browser version's frame delta.
pub(crate) fn scene_advance(last: &mut Option<f64>, scene_time: f64) -> f64 {
    let delta = last.map_or(0.0, |last| scene_time - last);
    *last = Some(scene_time);
    delta
}

/// What the next [`WaveField::record`] records: the disturbance pass (when something is
/// pressed), the steps, and always the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingWork {
    steps: u32,
    disturb: bool,
}

/// A WAVE FIELD: a 2D grid of water heights stepped on the GPU by the wave equation (one leapfrog
/// step per simulation tick), disturbed by drops ([`WaveField::drop`]), moving wakes
/// ([`WaveField::set_wake`]), seeded rain ([`WaveField::set_rain`]) and a pointer
/// ([`WaveField::stir_press`] and friends), optionally walled by a mask of shores and islands
/// ([`WaveField::set_mask`]), and read by anything as ONE picture, [`WaveField::surface_view`].
///
/// - THE PICTURE is the whole interface: an `Rgba16Float` texture of `columns x rows` texels - R
///   the height (field units, 0 = still water), G dh/dx and B dh/dy (per field unit), A the
///   Laplacian of the height (per field unit squared; positive in troughs, where waves focus
///   light). Texel (column, row) is the cell whose centre is at
///   `((column + 0.5) * cell.x, (row + 0.5) * cell.y)` in field units; row 0 is field y = 0. It is
///   filterable (sample it with a linear sampler and `textureSampleLevel`), and it is the same
///   texture every frame, rewritten by each frame that moves the clock (zero until the first).
/// - THE CLOCK: [`WaveField::prepare`] takes the SCENE TIME and steps at a FIXED RATE IN CLOCK
///   SECONDS ([`WaveFieldOptions::steps_per_second`]) over its advance since the last call: a
///   paused clock freezes the water, the clock's speed scales it, every display rate shows the
///   same water, and the picture is INTERPOLATED between the last two steps by the time left
///   over, so slow motion stays smooth. A long frame runs at most
///   [`WaveFieldOptions::max_steps_per_frame`] steps; the time beyond is dropped.
/// - IT CANNOT BE REWOUND: a scene time that goes back steps nothing, and the field stays as it
///   was - going back to second 12 shows the water as it is now, not as it was at 12 (as with
///   particles). Water as an exact function of time is the open-water waves'
///   ([`crate::OpenWaterWaves`]).
/// - DETERMINISTIC for the same options, rain seed, sequence of clock advances and inputs, ON ONE
///   GPU (two GPUs may differ in the last bits of floating point; a damped linear equation does
///   not amplify that). [`crate::CpuWaveField`] runs the same arithmetic on the CPU.
///
/// LIMITS: a height field - no splashes, breaking waves, spray or flow (nothing streams around
/// objects); the waves are non-dispersive (a drop makes one clean ring, not a train of rings); one
/// height per cell; the grid is fixed in place; heights are read on the GPU (on the CPU only by
/// reading the texture back, a few frames late). ONE `prepare` and one `record` per frame: the
/// uniform block is written once per frame (a `prepare` while the last plan is not yet recorded
/// does nothing, and its clock advance is counted by the next one).
pub(crate) struct WaveField {
    device: wgpu::Device,
    queue: wgpu::Queue,
    core: WaveCore,
    layout: wgpu::BindGroupLayout,
    disturb: wgpu::ComputePipeline,
    step: wgpu::ComputePipeline,
    publish: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    heights: [wgpu::Buffer; 2],
    mask: wgpu::Buffer,
    groups: [wgpu::BindGroup; 2],
    surface_view: wgpu::TextureView,
    /// Which height buffer holds the current state.
    current: usize,
    /// The scene time of the last `prepare` that planned (None: none yet).
    last_scene_time: Option<f64>,
    /// The plan written by `prepare`, waiting for `record`.
    pending: Option<PendingWork>,
    /// A reset asks for the height buffers to be cleared in the next `record`.
    clear_pending: bool,
    label: String,
}

impl WaveField {
    /// A calm wave field. Err (with what to change) for a grid outside [`WAVE_GRID_RANGE`], a
    /// size that is not positive, a rate or step cap out of range, or a wave speed too fast for
    /// the rate (the message names the lowest `steps_per_second` that holds it).
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, options: &WaveFieldOptions) -> Result<WaveField, GraphicsError> {
        let core = WaveCore::new(options)?;
        let label = options.label.clone().unwrap_or_else(|| "codebrix-hmd-graphics wave field".to_string());
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(&label),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE) }, count: None },
                storage(1, false),
                storage(2, false),
                storage(3, true),
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 }, count: None },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(&label), source: wgpu::ShaderSource::Wgsl(super::WAVE_FIELD.into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(&label), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = |entry: &str| device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(&label), layout: Some(&pipeline_layout), module: &module, entry_point: Some(entry), compilation_options: Default::default(), cache: None });
        let (disturb, step, publish) = (pipeline("disturb_field"), pipeline("step_field"), pipeline("publish_field"));
        let params = device.create_buffer(&wgpu::BufferDescriptor { label: Some(&label), size: PARAMS_SIZE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let cells = u64::from(options.columns) * u64::from(options.rows) * 4;
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC;
        let height_buffer = || device.create_buffer(&wgpu::BufferDescriptor { label: Some(&label), size: cells, usage, mapped_at_creation: false });
        let heights = [height_buffer(), height_buffer()];
        let mask = WaveField::empty_mask(device, &label);
        let surface = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&label),
            size: wgpu::Extent3d { width: options.columns, height: options.rows, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let surface_view = surface.create_view(&wgpu::TextureViewDescriptor::default());
        let groups = WaveField::groups(device, &layout, &label, &params, &heights, &mask, &surface_view);
        Ok(WaveField { device: device.clone(), queue: queue.clone(), core, layout, disturb, step, publish, params, heights, mask, groups, surface_view, current: 0, last_scene_time: None, pending: None, clear_pending: false, label })
    }

    /// The mask binding without a mask: one zero cell (the shader reads the mask only when the
    /// uniform's flag says there is one; the binding must still hold something).
    fn empty_mask(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: 4, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }

    /// The two bind groups: group `i` reads state `i` as the current heights and overwrites the
    /// other (the older state) with the next.
    fn groups(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &str, params: &wgpu::Buffer, heights: &[wgpu::Buffer; 2], mask: &wgpu::Buffer, surface: &wgpu::TextureView) -> [wgpu::BindGroup; 2] {
        let group = |current: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: heights[current].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: heights[1 - current].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: mask.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(surface) },
                ],
            })
        };
        [group(0), group(1)]
    }

    /// Changes how fast waves travel. Err (and nothing changed) when the speed is negative or too
    /// fast for the rate: the message gives the highest speed the rate allows and the lowest
    /// `steps_per_second` that would hold this one.
    pub(crate) fn set_wave_speed(&mut self, units_per_second: f32) -> Result<(), GraphicsError> {
        self.core.set_wave_speed(units_per_second)
    }

    /// Changes the fraction of a wave's height left after one second (0 to 1). Err outside.
    pub(crate) fn set_damping(&mut self, kept_per_second: f32) -> Result<(), GraphicsError> {
        self.core.set_damping(kept_per_second)
    }

    /// Changes what the edges do (an absorbing band's width is kept between 1 and half the
    /// smaller side).
    pub(crate) fn set_edge(&mut self, edge: WaveEdge) {
        self.core.set_edge(edge);
    }

    /// Shores and islands ([`WaveMask`]): solid cells (1) hold the water at 0 and reflect waves
    /// exactly like a wall; values between 0 and 1 are shallows that damp waves (absorbing
    /// shores). None removes the mask. Uploaded once per call (a new buffer and bind groups).
    /// Err when the mask's grid is not the field's.
    pub(crate) fn set_mask(&mut self, mask: Option<&WaveMask>) -> Result<(), GraphicsError> {
        self.core.set_mask(mask)?;
        self.mask = match mask {
            Some(mask) => {
                let cells: &[f32] = mask.cells();
                let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(&self.label), size: std::mem::size_of_val(cells) as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(cells));
                buffer
            }
            None => WaveField::empty_mask(&self.device, &self.label),
        };
        self.groups = WaveField::groups(&self.device, &self.layout, &self.label, &self.params, &self.heights, &self.mask, &self.surface_view);
        Ok(())
    }

    /// Queues a drop, pressed at the next frame that steps (at most
    /// [`MAX_WAVE_DROPS_PER_UPDATE`] per frame; the rest wait).
    pub(crate) fn drop(&mut self, drop: WaveDrop) {
        self.core.drop(drop);
    }

    /// Wake `slot` (0 to [`MAX_WAVE_WAKES`] - 1) follows `wake`; None stops it. Call it every
    /// frame with the moving thing's position. A wake that starts does not press a trough from
    /// where it last was. Err for a slot out of range.
    pub(crate) fn set_wake(&mut self, slot: usize, wake: Option<WaveWake>) -> Result<(), GraphicsError> {
        self.core.set_wake(slot, wake)
    }

    /// Rain: [`WaveRain::rate`] drops per simulated second at seeded places, sizes and depths;
    /// None stops it. The drops are numbered from the last reset, so the same seed and the same
    /// sequence of clock advances give the same rain.
    pub(crate) fn set_rain(&mut self, rain: Option<WaveRain>) {
        self.core.set_rain(rain);
    }

    /// Pointer `pointer` goes down at `point` (field units, for example from
    /// [`crate::WaterSurface::field_point`] of a controller's ray; None off the water): when no
    /// pointer is stirring, `stir.drop` is pressed there and wake slot [`MAX_WAVE_WAKES`] - 1
    /// starts there. One pointer stirs at a time; the others are ignored until it is released.
    pub(crate) fn stir_press(&mut self, pointer: u32, point: Option<Vec2>, stir: &WaveStir) {
        self.core.stir_press(pointer, point, stir);
    }

    /// The stirring pointer moves to `point` (None off the water: the wake stops there and starts
    /// again where the pointer comes back). Call it every frame while the pointer is down.
    pub(crate) fn stir_move(&mut self, pointer: u32, point: Option<Vec2>, stir: &WaveStir) {
        self.core.stir_move(pointer, point, stir);
    }

    /// The stirring pointer goes up (or is cancelled): its wake stops.
    pub(crate) fn stir_release(&mut self, pointer: u32) {
        self.core.stir_release(pointer);
    }

    /// Calm water again: the height buffers are cleared in the next [`WaveField::record`] and a
    /// fresh (flat) picture is published; queued drops are discarded, wakes keep following but
    /// press nothing from where they were, and the rain starts over from its seed. A plan
    /// prepared and not yet recorded is replaced (its steps are not run).
    pub(crate) fn reset(&mut self) {
        self.core.reset();
        self.clear_pending = true;
        let params = self.core.params(&UpdatePlan::default());
        self.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.pending = Some(PendingWork { steps: 0, disturb: false });
    }

    /// THE FRAME'S CPU HALF: the scene time's advance since the last call becomes the fixed
    /// rate's steps (at most `max_steps_per_frame`; the first call, a call at the same time again,
    /// a time that goes back or one that is not finite: none), the queued disturbances, the rain's
    /// new drops and each wake's stretch since it was last pressed; the uniform block is written
    /// now and the compute work waits for [`WaveField::record`]. An advance too short for a step
    /// still publishes a new picture (the interpolation moves on).
    pub(crate) fn prepare(&mut self, scene_time: f64) {
        if self.pending.is_some() || !scene_time.is_finite() {
            // The last plan is not recorded yet (its uniforms would be overwritten), or the time
            // is not a time: nothing now; the advance is counted by the next call.
            return;
        }
        let delta = scene_advance(&mut self.last_scene_time, scene_time);
        let Some(plan) = self.core.plan(delta) else { return };
        let params = self.core.params(&plan);
        self.queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        self.pending = Some(PendingWork { steps: plan.steps, disturb: !plan.is_calm() });
    }

    /// True when [`WaveField::record`] has something to record (a plan or a clear).
    pub(crate) fn has_work(&self) -> bool {
        self.pending.is_some() || self.clear_pending
    }

    /// Records the frame's work into `encoder`, outside any render pass and before anything reads
    /// the picture this frame: a pending reset's clear of both height buffers, then ONE compute
    /// pass (with `timestamps` at its beginning and end) of the disturbances, the steps and the
    /// picture. Nothing (and no pass, so the timestamps are not written) without a plan.
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        if self.clear_pending {
            encoder.clear_buffer(&self.heights[0], 0, None);
            encoder.clear_buffer(&self.heights[1], 0, None);
            self.clear_pending = false;
        }
        let Some(work) = self.pending.take() else { return };
        let options = self.core.options();
        let (x, y) = (options.columns.div_ceil(WORKGROUP), options.rows.div_ceil(WORKGROUP));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(&self.label), timestamp_writes: timestamps });
        if work.disturb {
            pass.set_pipeline(&self.disturb);
            pass.set_bind_group(0, &self.groups[self.current], &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        if work.steps > 0 {
            pass.set_pipeline(&self.step);
            for _ in 0..work.steps {
                pass.set_bind_group(0, &self.groups[self.current], &[]);
                pass.dispatch_workgroups(x, y, 1);
                self.current = 1 - self.current;
            }
        }
        pass.set_pipeline(&self.publish);
        pass.set_bind_group(0, &self.groups[self.current], &[]);
        pass.dispatch_workgroups(x, y, 1);
    }

    /// THE PICTURE OF THE SURFACE (see [`WaveField`]): a view of the `Rgba16Float`,
    /// `columns x rows` texture, for a filterable float binding (`texture_2d<f32>`). The same view
    /// every frame; read it after this frame's [`WaveField::record`].
    pub(crate) fn surface_view(&self) -> &wgpu::TextureView {
        &self.surface_view
    }

    /// The snapshot numbers together.
    pub(crate) fn info(&self) -> WaveFieldInfo {
        let options = self.core.options();
        WaveFieldInfo { columns: options.columns, rows: options.rows, size: options.size, cell_size: self.core.cell_size(), simulated_time: self.core.simulated_time(), steps_taken: self.core.steps_taken(), last_step_count: self.core.last_step_count() }
    }
}
