//! Particle systems: a fixed number of particles simulated on the GPU by one compute step per
//! frame (`particles.wgsl`), drawn in each eye with the glow shader's particle entry points, with
//! [`ParticleSystemOptions`], [`ParticleEmitter`], [`EmitterShape`], [`ParticleSettings`] and
//! [`ParticleStretch`] - the WebPlatform particle system's types, defaults and step shader
//! (unchanged), driven by the scene time instead of a canvas frame.
//!
//! STEREO: the step does not depend on the eye: it runs ONCE per frame, before the eye passes
//! (recorded by [`crate::Scene::render_shadows`], which every frame records first), and both eye
//! passes draw the same instance records; the camera-facing quads are built in each eye's view
//! space (they face each eye), and a stretched sprite is stretched along its motion as each eye
//! sees it.
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why:
//! - The step's delta is the scene time's advance since the system's last frame (the session's
//!   native clock), not a canvas frame's delta; the first frame after creation steps 0 s.
//! - Systems are retained and named by [`crate::ParticleSystemId`]: the browser's `update(frame,
//!   delta)` and `draw(pass, camera)` calls are the scene's frame (prepare, the frame work, each
//!   eye pass); `draw_lit` became the `lit` switch ([`crate::Scene::set_particles_lit`]).
//! - A reset clears the buffers in the next frame's work instead of in a caller's frame.
//! - The shape texture is a scene texture id.

use std::collections::VecDeque;

use glam::{Mat4, UVec4, Vec2, Vec3, Vec4};

use crate::effects::glow::GlowBlend;
use crate::effects::particle_math::{SpawnBatch, SpawnRange, alive_at_most, prune_batches, spawn_count, split_spawns, step_seconds};
use crate::error::GraphicsError;
use crate::ids::{ParticleSystemId, Slots, TextureId};
use crate::render::gpu::{GpuTexture, HDR_FORMAT};
use crate::settings::{EyeCamera, Lighting};

/// The bytes of one particle's state on the GPU: position + age, velocity + lifetime.
const PARTICLE_SIZE: u64 = 32;
/// The bytes of one instance record (the glow shader's instance layout, three vec4).
const INSTANCE_SIZE: u64 = 48;
/// The step shader's workgroup size.
const WORKGROUP: u32 = 64;
/// The bytes of the glow shader's globals (view, projection, seven vec4).
const GLOBALS_BYTES: u64 = 2 * 64 + 7 * 16;

/// Where an emitter starts its particles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EmitterShape {
    /// At the emitter's position.
    Point,
    /// Anywhere in a ball of this radius around the position (evenly in volume).
    Sphere {
        /// The radius in metres.
        radius: f32,
    },
    /// Anywhere in a box around the position, aligned with the world's axes.
    Box {
        /// Half the box's size on each axis, in metres.
        half_extents: Vec3,
    },
    /// On a disc of this radius around the position, facing the emitter's direction, and moving
    /// within `angle` (radians, from the direction) - the emitter's `spread` is not used.
    Cone {
        /// The radius of the base disc in metres (0: a point).
        radius: f32,
        /// The half-angle of the cone in radians.
        angle: f32,
    },
}

/// An emitter of a particle system: where, how many and how fast. It may move every frame (set
/// it with [`crate::Scene::set_particle_emitter`]); particles of a moving emitter start along its
/// path through the frame's step, not in clumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleEmitter {
    /// The shape particles start in. Default [`EmitterShape::Point`].
    pub shape: EmitterShape,
    /// The centre, world space, metres.
    pub position: Vec3,
    /// The main direction particles move in (normalised for use; zero means +Y). Default +Y.
    pub direction: Vec3,
    /// How far starting directions may stray from `direction`, in radians (0: all along it; pi:
    /// every direction). Default 0.3.
    pub spread: f32,
    /// Particles per second (0: only bursts). Default 50.
    pub rate: f32,
    /// The slowest starting speed, metres per second. Default 1.
    pub speed_min: f32,
    /// The fastest starting speed. Default 2.
    pub speed_max: f32,
    /// The shortest life in seconds. Default 1.
    pub lifetime_min: f32,
    /// The longest life in seconds. Default 2.
    pub lifetime_max: f32,
}

impl Default for ParticleEmitter {
    fn default() -> ParticleEmitter {
        ParticleEmitter { shape: EmitterShape::Point, position: Vec3::ZERO, direction: Vec3::Y, spread: 0.3, rate: 50.0, speed_min: 1.0, speed_max: 2.0, lifetime_min: 1.0, lifetime_max: 2.0 }
    }
}

impl ParticleEmitter {
    /// Places the emitter by a world transform - for example a model node's
    /// ([`crate::Scene::node_world_matrix`]), so the emitter follows the node: the position is the
    /// transform's translation and the direction its +Y axis.
    pub fn place(&mut self, world: Mat4) {
        self.position = world.w_axis.truncate();
        let direction = world.transform_vector3(Vec3::Y);
        if direction.length_squared() > 0.0 {
            self.direction = direction.normalize();
        }
    }

    /// The direction as the step uses it: unit length, +Y for a zero vector.
    pub(crate) fn axis(&self) -> Vec3 {
        self.direction.try_normalize().unwrap_or(Vec3::Y)
    }
}

/// How particles move and look over their life.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleSettings {
    /// A constant acceleration in metres per second squared (gravity, a draught). Default zero.
    pub acceleration: Vec3,
    /// Air drag: the velocity falls by `exp(-drag * dt)` each step (0: none). Default 0.
    pub drag: f32,
    /// The size (width, metres) at birth. Default 0.2.
    pub size_at_birth: f32,
    /// The size at death. Default 0.05.
    pub size_at_death: f32,
    /// The linear colour at birth. Default warm white.
    pub color_at_birth: Vec3,
    /// The linear colour at death. Default orange-red.
    pub color_at_death: Vec3,
    /// The opacity at birth, 0..1. Default 1.
    pub opacity_at_birth: f32,
    /// The opacity at death, 0..1. Default 1.
    pub opacity_at_death: f32,
    /// Multiplies the colour; above the bloom threshold on the HDR path makes particles bloom.
    /// Default 1.
    pub intensity: f32,
    /// The last part of the life (0..1) over which a particle fades out smoothly. Default 0.3.
    pub fade_out: f32,
}

impl Default for ParticleSettings {
    fn default() -> ParticleSettings {
        ParticleSettings {
            acceleration: Vec3::ZERO,
            drag: 0.0,
            size_at_birth: 0.2,
            size_at_death: 0.05,
            color_at_birth: Vec3::new(1.0, 0.9, 0.7),
            color_at_death: Vec3::new(1.0, 0.3, 0.05),
            opacity_at_birth: 1.0,
            opacity_at_death: 1.0,
            intensity: 1.0,
            fade_out: 0.3,
        }
    }
}

/// VELOCITY-STRETCHED SPRITES (off by default, [`crate::Scene::set_particle_stretch`]): each
/// particle is drawn longer along its motion as the eye sees it - sparks become streaks, rain
/// becomes lines - and keeps its width. The length is the size plus the distance the particle
/// moves across the eye's view in `factor` seconds, never more than `max` sizes; a particle
/// standing still, or coming straight at the eye, stays round. The texture's horizontal runs
/// along the motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleStretch {
    /// The seconds of motion the sprite spans (0: no stretch). Default 0.05.
    pub factor: f32,
    /// The longest a sprite gets, in sizes (at least 1). Default 4.
    pub max: f32,
}

impl Default for ParticleStretch {
    fn default() -> ParticleStretch {
        ParticleStretch { factor: 0.05, max: 4.0 }
    }
}

impl ParticleStretch {
    /// The shader's terms: the factor at least 0, the longest length at least 1 size (so a
    /// longest length above 0 means "on").
    pub(crate) fn shader_terms(self) -> Vec2 {
        let factor = if self.factor.is_finite() { self.factor.max(0.0) } else { 0.0 };
        let max = if self.max.is_finite() { self.max.max(1.0) } else { 1.0 };
        Vec2::new(factor, max)
    }
}

/// The settings fixed when a particle system is made.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleSystemOptions {
    /// The most particles alive at once (1 to [`MAX_PARTICLE_CAPACITY`]). When more are emitted,
    /// the OLDEST emitted are replaced. Every frame draws the whole capacity (a dead particle
    /// costs one vertex stage per corner and no pixels): choose it to fit the rate times the
    /// longest life. Default 1024.
    pub capacity: u32,
    /// The seed of the GPU's random numbers: the same seed and the same sequence of steps (and of
    /// emitter settings and bursts) give the same particles. Default 1.
    pub seed: u32,
    /// Additive (order-independent; the default) or ordinary transparency (NOT sorted).
    pub blend: GlowBlend,
    /// The longest step in seconds: a longer frame (after a stall) is simulated as this much.
    /// Default 0.1.
    pub max_step: f32,
    /// The label of the system's buffers (for debugging tools).
    pub label: Option<String>,
}

impl Default for ParticleSystemOptions {
    fn default() -> ParticleSystemOptions {
        ParticleSystemOptions { capacity: 1024, seed: 1, blend: GlowBlend::Additive, max_step: 0.1, label: None }
    }
}

/// The most particles a system may hold.
pub const MAX_PARTICLE_CAPACITY: u32 = 1 << 20;
/// The most emitters a system may have, its first emitter included. The emitters that spawn in a
/// step are written to a storage buffer the step reads (96 bytes each) and a spawned particle
/// finds its emitter by a binary search of their ranges: at this cap at most 8 reads.
pub const MAX_PARTICLE_EMITTERS: usize = 256;

/// What a particle system has done (C#: `SpawnedCount`, `SimulatedTime`, `AliveAtMost`), as of
/// the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleSystemInfo {
    /// The most particles alive at once.
    pub capacity: u32,
    /// The emitters, the first one included.
    pub emitters: usize,
    /// The particles spawned since creation or the last reset (wrapping at 2^32).
    pub spawned: u32,
    /// AT MOST how many particles are alive now: those of the steps whose particles may still
    /// live, never more than the capacity (an upper bound worked out on the CPU, exact when every
    /// particle lives the longest life).
    pub alive_at_most: u32,
    /// The simulated seconds since creation or the last reset (the sum of the steps).
    pub simulated_time: f64,
}

/// The step shader's uniforms (112 bytes; the WGSL struct `Params`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParticleParams {
    /// xyz: acceleration; w: drag.
    pub(crate) forces: Vec4,
    /// Size at birth, at death; fade-out; intensity.
    pub(crate) size: Vec4,
    /// rgb: colour at birth; a: opacity at birth.
    pub(crate) birth: Vec4,
    /// rgb: colour at death; a: opacity at death.
    pub(crate) death: Vec4,
    /// x: the step in seconds.
    pub(crate) step: Vec4,
    /// The first slot spawned into, the count spawned (by every emitter together), the index of
    /// the first spawned particle (counted from creation, wrapping), the seed.
    pub(crate) spawn: UVec4,
    /// x: the capacity; y: the emitter records of the step (the emitters that spawn in it).
    pub(crate) counts: UVec4,
}

const PARAMS_SIZE: u64 = 112;
const _: () = assert!(std::mem::size_of::<ParticleParams>() == PARAMS_SIZE as usize);
// SAFETY: #[repr(C)]; five Vec4 and two UVec4 (16 bytes each, 4-byte aligned), no padding (size
// asserted above); any bits are valid.
unsafe impl bytemuck::Zeroable for ParticleParams {}
// SAFETY: as above; Copy and 'static.
unsafe impl bytemuck::Pod for ParticleParams {}

/// One emitter's record in the step shader's emitter buffer (96 bytes; the WGSL struct
/// `Emitter`): written for each emitter that spawns in a step, in emitter order.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EmitterRecord {
    /// xyz: the emitter's centre now; w: the shape (0 point, 1 sphere, 2 box, 3 cone).
    pub(crate) center: Vec4,
    /// xyz: the emitter's centre at the previous step.
    pub(crate) previous: Vec4,
    /// xyz: the unit direction; w: the spread of the directions (the cone's angle for a cone).
    pub(crate) direction: Vec4,
    /// Sphere: x radius; box: xyz half extents; cone: x radius.
    pub(crate) shape: Vec4,
    /// Speed min, max; lifetime min, max.
    pub(crate) speed_life: Vec4,
    /// x: the emitter's first order in the step's spawn range; y: its count.
    pub(crate) spawn: UVec4,
}

const EMITTER_RECORD_SIZE: u64 = 96;
const _: () = assert!(std::mem::size_of::<EmitterRecord>() == EMITTER_RECORD_SIZE as usize);
// SAFETY: #[repr(C)]; five Vec4 and a UVec4 (16 bytes each), no padding (size asserted above); any
// bits are valid.
unsafe impl bytemuck::Zeroable for EmitterRecord {}
// SAFETY: as above; Copy and 'static.
unsafe impl bytemuck::Pod for EmitterRecord {}

impl EmitterRecord {
    /// The record of `emitter`, whose centre at the previous step was `previous` (None: where it
    /// is now), spawning `count` particles from order `first` of the step's range.
    pub(crate) fn new(emitter: &ParticleEmitter, previous: Option<Vec3>, first: u32, count: u32) -> EmitterRecord {
        let (kind, shape, spread) = match emitter.shape {
            EmitterShape::Point => (0.0, Vec4::ZERO, emitter.spread),
            EmitterShape::Sphere { radius } => (1.0, Vec4::new(radius.max(0.0), 0.0, 0.0, 0.0), emitter.spread),
            EmitterShape::Box { half_extents } => (2.0, half_extents.max(Vec3::ZERO).extend(0.0), emitter.spread),
            EmitterShape::Cone { radius, angle } => (3.0, Vec4::new(radius.max(0.0), 0.0, 0.0, 0.0), angle),
        };
        EmitterRecord {
            center: emitter.position.extend(kind),
            previous: previous.unwrap_or(emitter.position).extend(0.0),
            direction: emitter.axis().extend(spread.clamp(0.0, std::f32::consts::PI)),
            shape,
            speed_life: Vec4::new(emitter.speed_min, emitter.speed_max.max(emitter.speed_min), emitter.lifetime_min.max(1e-3), emitter.lifetime_max.max(emitter.lifetime_min).max(1e-3)),
            spawn: UVec4::new(first, count, 0, 0),
        }
    }
}

/// What the CPU keeps per emitter between steps: the fraction of a particle carried to the next
/// step, the burst waiting for the next step that moves the clock, and the centre at the last
/// step.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EmitterState {
    carried: f64,
    pending_burst: u32,
    previous_position: Option<Vec3>,
}

/// The CPU half of a step of `dt` seconds for every emitter (`states[i]` is `emitters[i]`'s):
/// each emitter's count from its rate, its carried fraction and its waiting burst; the step's
/// range split across them ([`split_spawns`], at most `capacity`); the records of those that
/// spawn, moving from their centre at the last step; and then each emitter's centre kept for the
/// next.
pub(crate) fn plan_step(emitters: &[ParticleEmitter], states: &mut [EmitterState], dt: f32, capacity: u32) -> (Vec<SpawnRange>, Vec<EmitterRecord>) {
    let mut counts = Vec::with_capacity(emitters.len());
    for (emitter, state) in emitters.iter().zip(states.iter_mut()) {
        let (count, carried, pending) = spawn_count(state.carried, emitter.rate, dt, state.pending_burst, capacity);
        state.carried = carried;
        state.pending_burst = pending;
        counts.push(count);
    }
    let ranges = split_spawns(&counts, capacity);
    let records = ranges.iter().map(|range| EmitterRecord::new(&emitters[range.emitter], states[range.emitter].previous_position, range.first, range.count)).collect();
    for (emitter, state) in emitters.iter().zip(states.iter_mut()) {
        state.previous_position = Some(emitter.position);
    }
    (ranges, records)
}

/// The live-particle bound's batches of a step, one per emitter that spawned: its count and the
/// longest life it gives.
pub(crate) fn spawn_batches(emitters: &[ParticleEmitter], ranges: &[SpawnRange]) -> Vec<(u32, f32)> {
    ranges.iter().map(|range| (range.count, emitters[range.emitter].lifetime_max.max(emitters[range.emitter].lifetime_min).max(1e-3))).collect()
}

/// The step shader's uniforms from the settings, the step, the spawn word (first slot, count,
/// first particle index, seed) and the counts (capacity, emitter records).
pub(crate) fn particle_params(s: &ParticleSettings, dt: f32, spawn: UVec4, counts: UVec4) -> ParticleParams {
    ParticleParams {
        forces: s.acceleration.extend(s.drag.max(0.0)),
        size: Vec4::new(s.size_at_birth.max(0.0), s.size_at_death.max(0.0), s.fade_out.clamp(0.0, 1.0), s.intensity.max(0.0)),
        birth: s.color_at_birth.max(Vec3::ZERO).extend(s.opacity_at_birth.clamp(0.0, 1.0)),
        death: s.color_at_death.max(Vec3::ZERO).extend(s.opacity_at_death.clamp(0.0, 1.0)),
        step: Vec4::new(dt, 0.0, 0.0, 0.0),
        spawn,
        counts,
    }
}

/// The check of [`ParticleSystemOptions::capacity`].
pub(crate) fn check_capacity(capacity: u32) -> Result<(), GraphicsError> {
    if !(1..=MAX_PARTICLE_CAPACITY).contains(&capacity) {
        return Err(GraphicsError::new(format!("A particle system holds 1 to {MAX_PARTICLE_CAPACITY} particles; ParticleSystemOptions::capacity is {capacity}.")));
    }
    Ok(())
}

/// One system: its CPU state and its GPU buffers.
struct System {
    capacity: u32,
    seed: u32,
    blend: GlowBlend,
    max_step: f32,
    label: String,
    /// The emitters (0 is the first, which always stays).
    emitters: Vec<ParticleEmitter>,
    states: Vec<EmitterState>,
    settings: ParticleSettings,
    stretch: Option<ParticleStretch>,
    lit: bool,
    visible: bool,
    texture: Option<(TextureId, wgpu::TextureView)>,
    cursor: u32,
    spawned: u32,
    time: f64,
    batches: VecDeque<SpawnBatch>,
    /// The scene time of the system's last frame (None: no frame yet).
    last_scene_time: Option<f64>,
    /// A step was planned this frame: its dispatch is recorded in the frame work.
    step_pending: bool,
    /// A reset asks for the buffers to be cleared in the next frame work.
    clear_pending: bool,
    params: wgpu::Buffer,
    particles: wgpu::Buffer,
    instances: wgpu::Buffer,
    emitter_records: wgpu::Buffer,
    emitter_record_capacity: u64,
    step_group: Option<wgpu::BindGroup>,
    globals: [wgpu::Buffer; 2],
    globals_groups: [wgpu::BindGroup; 2],
    /// Multiview: both eyes' globals in one buffer (`array<Globals, 2>`) and its group.
    pair: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    shape_group: wgpu::BindGroup,
}

/// The particle systems of a scene and their pipelines (made when the first system is made).
pub(crate) struct ParticleRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    systems: Slots<ParticleSystemId, System>,
    step_layout: wgpu::BindGroupLayout,
    step_pipeline: wgpu::ComputePipeline,
    globals_layout: wgpu::BindGroupLayout,
    shape_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white: wgpu::TextureView,
    pipeline_layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    /// The one-pass (multiview) shader, made on first use.
    module_mv: Option<wgpu::ShaderModule>,
    /// (lit, blend, hdr, multiview) -> pipeline.
    pipelines: Vec<((bool, GlowBlend, bool, bool), wgpu::RenderPipeline)>,
    /// Multiview: write the pairs and make the one-pass pipelines (set by the scene).
    pub(crate) multiview: bool,
    color_format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

impl ParticleRenderer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, sample_count: u32, white: &wgpu::TextureView) -> ParticleRenderer {
        let step_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics particle step"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::COMPUTE, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(PARAMS_SIZE) }, count: None },
                storage_entry(1, false),
                storage_entry(2, false),
                storage_entry(3, true),
            ],
        });
        let step_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics particle step"), source: wgpu::ShaderSource::Wgsl(include_str!("particles.wgsl").into()) });
        let step_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics particle step"), bind_group_layouts: &[Some(&step_layout)], immediate_size: 0 });
        let step_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("codebrix-hmd-graphics particle step"), layout: Some(&step_pipeline_layout), module: &step_module, entry_point: Some("step_particles"), compilation_options: Default::default(), cache: None });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics particles"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let shape_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics particle shape"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics particle shape"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics particles"), bind_group_layouts: &[Some(&globals_layout), Some(&shape_layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics particles"), source: wgpu::ShaderSource::Wgsl(include_str!("glow.wgsl").into()) });
        ParticleRenderer {
            device: device.clone(),
            queue: queue.clone(),
            systems: Slots::default(),
            step_layout,
            step_pipeline,
            globals_layout,
            shape_layout,
            sampler,
            white: white.clone(),
            pipeline_layout,
            module,
            module_mv: None,
            pipelines: Vec::new(),
            multiview: false,
            color_format,
            depth_format,
            sample_count,
        }
    }

    fn shape_group(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics particle shape"),
            layout: &self.shape_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) }],
        })
    }

    pub(crate) fn create(&mut self, options: &ParticleSystemOptions) -> Result<ParticleSystemId, GraphicsError> {
        check_capacity(options.capacity)?;
        let label = options.label.clone().unwrap_or_else(|| "codebrix-hmd-graphics particles".to_string());
        let buffer = |size: u64, usage: wgpu::BufferUsages| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some(&label), size, usage, mapped_at_creation: false });
        let params = buffer(PARAMS_SIZE, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        // New buffers read 0: every slot starts never born (lifetime 0), every instance collapsed.
        let particles = buffer(u64::from(options.capacity) * PARTICLE_SIZE, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let instances = buffer(u64::from(options.capacity) * INSTANCE_SIZE, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST);
        let emitter_records = buffer(EMITTER_RECORD_SIZE, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let globals = [0, 1].map(|_| buffer(GLOBALS_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST));
        let globals_groups = [0, 1].map(|i| self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(&label), layout: &self.globals_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals[i].as_entire_binding() }] }));
        let shape_group = self.shape_group(&self.white);
        let system = System {
            capacity: options.capacity,
            seed: options.seed,
            blend: options.blend,
            max_step: options.max_step,
            label,
            emitters: vec![ParticleEmitter::default()],
            states: vec![EmitterState::default()],
            settings: ParticleSettings::default(),
            stretch: None,
            lit: false,
            visible: true,
            texture: None,
            cursor: 0,
            spawned: 0,
            time: 0.0,
            batches: VecDeque::new(),
            last_scene_time: None,
            step_pending: false,
            clear_pending: false,
            params,
            particles,
            instances,
            emitter_records,
            emitter_record_capacity: 1,
            step_group: None,
            globals,
            globals_groups,
            pair: None,
            shape_group,
        };
        Ok(self.systems.insert(system))
    }

    pub(crate) fn destroy(&mut self, id: ParticleSystemId) -> bool {
        self.systems.remove(id).is_some()
    }

    pub(crate) fn emitter(&self, id: ParticleSystemId, index: usize) -> Option<ParticleEmitter> {
        self.systems.get(id)?.emitters.get(index).copied()
    }

    pub(crate) fn set_emitter(&mut self, id: ParticleSystemId, index: usize, emitter: ParticleEmitter) -> bool {
        self.systems.get_mut(id).and_then(|s| s.emitters.get_mut(index)).map(|e| *e = emitter).is_some()
    }

    pub(crate) fn add_emitter(&mut self, id: ParticleSystemId, emitter: ParticleEmitter) -> Result<usize, GraphicsError> {
        let system = self.systems.get_mut(id).ok_or_else(|| GraphicsError::new("No such particle system."))?;
        if system.emitters.len() >= MAX_PARTICLE_EMITTERS {
            return Err(GraphicsError::new(format!("A particle system has at most {MAX_PARTICLE_EMITTERS} emitters; remove one before adding another, or use a second system.")));
        }
        system.emitters.push(emitter);
        system.states.push(EmitterState::default());
        Ok(system.emitters.len() - 1)
    }

    pub(crate) fn remove_emitter(&mut self, id: ParticleSystemId, index: usize) -> Result<ParticleEmitter, GraphicsError> {
        let system = self.systems.get_mut(id).ok_or_else(|| GraphicsError::new("No such particle system."))?;
        if index == 0 || index >= system.emitters.len() {
            return Err(GraphicsError::new(format!("A particle system's emitter {index} cannot be removed: the system has emitters 0 to {}, and emitter 0 always stays (set its rate to 0 to quiet it).", system.emitters.len() - 1)));
        }
        system.states.remove(index);
        Ok(system.emitters.remove(index))
    }

    pub(crate) fn burst(&mut self, id: ParticleSystemId, index: usize, count: u32) -> bool {
        self.systems.get_mut(id).and_then(|s| s.states.get_mut(index)).map(|state| state.pending_burst = state.pending_burst.saturating_add(count)).is_some()
    }

    pub(crate) fn set_settings(&mut self, id: ParticleSystemId, settings: ParticleSettings) -> bool {
        self.systems.get_mut(id).map(|s| s.settings = settings).is_some()
    }

    pub(crate) fn settings(&self, id: ParticleSystemId) -> Option<ParticleSettings> {
        self.systems.get(id).map(|s| s.settings)
    }

    pub(crate) fn set_stretch(&mut self, id: ParticleSystemId, stretch: Option<ParticleStretch>) -> bool {
        self.systems.get_mut(id).map(|s| s.stretch = stretch).is_some()
    }

    pub(crate) fn set_lit(&mut self, id: ParticleSystemId, lit: bool) -> bool {
        self.systems.get_mut(id).map(|s| s.lit = lit).is_some()
    }

    pub(crate) fn set_visible(&mut self, id: ParticleSystemId, visible: bool) -> bool {
        self.systems.get_mut(id).map(|s| s.visible = visible).is_some()
    }

    /// Gives the particles the shape of a texture (its view), or the round falloff (None).
    pub(crate) fn set_texture(&mut self, id: ParticleSystemId, texture: Option<(TextureId, &GpuTexture)>) -> bool {
        let group = self.shape_group(texture.map_or(&self.white, |t| &t.1.view));
        self.systems
            .get_mut(id)
            .map(|s| {
                s.texture = texture.map(|(id, t)| (id, t.view.clone()));
                s.shape_group = group;
            })
            .is_some()
    }

    pub(crate) fn reset(&mut self, id: ParticleSystemId) -> bool {
        self.systems
            .get_mut(id)
            .map(|s| {
                s.clear_pending = true;
                s.step_pending = false;
                s.cursor = 0;
                s.spawned = 0;
                s.time = 0.0;
                s.batches.clear();
                for state in &mut s.states {
                    *state = EmitterState::default();
                }
            })
            .is_some()
    }

    pub(crate) fn info(&self, id: ParticleSystemId) -> Option<ParticleSystemInfo> {
        let s = self.systems.get(id)?;
        Some(ParticleSystemInfo { capacity: s.capacity, emitters: s.emitters.len(), spawned: s.spawned, alive_at_most: alive_at_most(&s.batches, s.time, s.capacity), simulated_time: s.time })
    }

    /// The frame's CPU half: each system's step planned from the scene time's advance (its
    /// uniforms and emitter records written), and every visible system's globals for both eyes.
    pub(crate) fn prepare(&mut self, eyes: &[EyeCamera; 2], scene_time: f64, lighting: &Lighting) {
        let (device, queue) = (&self.device, &self.queue);
        for (_, s) in self.systems.iter_mut() {
            let delta = s.last_scene_time.map_or(0.0, |last| scene_time - last);
            s.last_scene_time = Some(scene_time);
            let dt = step_seconds(delta, s.max_step);
            if dt > 0.0 {
                let (ranges, records) = plan_step(&s.emitters, &mut s.states, dt, s.capacity);
                let batches = spawn_batches(&s.emitters, &ranges);
                let count: u32 = ranges.iter().map(|range| range.count).sum();
                if records.len() as u64 > s.emitter_record_capacity {
                    let capacity = (records.len() as u64).next_power_of_two();
                    s.emitter_records = device.create_buffer(&wgpu::BufferDescriptor { label: Some(&s.label), size: capacity * EMITTER_RECORD_SIZE, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                    s.emitter_record_capacity = capacity;
                    s.step_group = None;
                }
                if !records.is_empty() {
                    queue.write_buffer(&s.emitter_records, 0, bytemuck::cast_slice(&records));
                }
                let params = particle_params(&s.settings, dt, UVec4::new(s.cursor, count, s.spawned, s.seed), UVec4::new(s.capacity, records.len() as u32, 0, 0));
                queue.write_buffer(&s.params, 0, bytemuck::bytes_of(&params));
                s.cursor = ((u64::from(s.cursor) + u64::from(count)) % u64::from(s.capacity)) as u32;
                s.spawned = s.spawned.wrapping_add(count);
                s.time += f64::from(dt);
                for (count, longest_life) in batches {
                    s.batches.push_back(SpawnBatch { end: s.time, count, longest_life });
                }
                prune_batches(&mut s.batches, s.time);
                s.step_pending = true;
            }
            if s.step_group.is_none() {
                s.step_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&s.label),
                    layout: &self.step_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: s.params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: s.particles.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: s.instances.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: s.emitter_records.as_entire_binding() },
                    ],
                }));
            }
            if !s.visible {
                continue;
            }
            let stretch = s.stretch.map(ParticleStretch::shader_terms).unwrap_or(Vec2::ZERO);
            if self.multiview && s.pair.is_none() {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some(&s.label), size: 2 * GLOBALS_BYTES, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some(&s.label), layout: &self.globals_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
                s.pair = Some((buffer, group));
            }
            for (eye, camera) in eyes.iter().enumerate() {
                let u = particle_globals(camera, scene_time, s.texture.is_some(), stretch, lighting);
                queue.write_buffer(&s.globals[eye], 0, bytemuck::cast_slice(&u));
                if let (true, Some((pair, _))) = (self.multiview, &s.pair) {
                    queue.write_buffer(pair, eye as u64 * GLOBALS_BYTES, bytemuck::cast_slice(&u));
                }
            }
        }
    }

    /// True when the frame work has something to record (a step or a clear).
    pub(crate) fn has_work(&self) -> bool {
        self.systems.iter().any(|(_, s)| s.step_pending || s.clear_pending)
    }

    /// Records the frame's clears and steps into `encoder` (one compute pass for every step),
    /// with `timestamps` at the pass's beginning.
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        for (_, s) in self.systems.iter_mut() {
            if s.clear_pending {
                encoder.clear_buffer(&s.particles, 0, None);
                encoder.clear_buffer(&s.instances, 0, None);
                s.clear_pending = false;
            }
        }
        if !self.systems.iter().any(|(_, s)| s.step_pending) {
            return;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("codebrix-hmd-graphics particle steps"), timestamp_writes: timestamps });
        pass.set_pipeline(&self.step_pipeline);
        for (_, s) in self.systems.iter_mut() {
            if !s.step_pending {
                continue;
            }
            s.step_pending = false;
            if let Some(group) = &s.step_group {
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(s.capacity.div_ceil(WORKGROUP), 1, 1);
            }
        }
    }

    fn pipeline(&mut self, lit: bool, blend: GlowBlend, hdr: bool, multiview: bool) -> usize {
        if let Some(i) = self.pipelines.iter().position(|p| p.0 == (lit, blend, hdr, multiview)) {
            return i;
        }
        let device = &self.device;
        let module = if multiview {
            &*self.module_mv.get_or_insert_with(|| {
                let source = crate::render::multiview::multiview_source(include_str!("glow.wgsl"), "globals", crate::render::multiview::GLOW_PER_EYE);
                device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics particles multiview"), source: wgpu::ShaderSource::Wgsl(source.into()) })
            })
        } else {
            &self.module
        };
        let instance = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let buffers = [wgpu::VertexBufferLayout { array_stride: INSTANCE_SIZE, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance }];
        let blend_state = match blend {
            // ADAPT: wgpu 29.0.3 has no BlendComponent::ADDITIVE; written out (One + One).
            GlowBlend::Additive => wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } },
            GlowBlend::Transparent => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        };
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics particles"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState { module, entry_point: Some(if lit { "vs_lit" } else { "vs_main" }), compilation_options: Default::default(), buffers: &buffers },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: if hdr { HDR_FORMAT } else { self.color_format }, blend: Some(blend_state), write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState::default(),
            // Tested against what is solid, never writing depth (particles do not hide each other).
            depth_stencil: Some(wgpu::DepthStencilState { format: self.depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: self.sample_count, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: if multiview { crate::render::multiview::both_views() } else { None },
            cache: None,
        });
        self.pipelines.push(((lit, blend, hdr, multiview), pipeline));
        self.pipelines.len() - 1
    }

    /// Makes the pipelines this frame's visible systems need (before the eye passes).
    pub(crate) fn ensure_pipelines(&mut self, hdr: bool) {
        let wanted: Vec<(bool, GlowBlend)> = self.systems.iter().filter(|(_, s)| s.visible).map(|(_, s)| (s.lit, s.blend)).collect();
        for (lit, blend) in wanted {
            self.pipeline(lit, blend, hdr, false);
            if self.multiview {
                self.pipeline(lit, blend, hdr, true);
            }
        }
    }

    /// Draws every visible system into eye `eye`'s pass: one instanced draw of the whole capacity
    /// each (dead particles collapse to nothing).
    /// With `eye` [`crate::render::models::BOTH_EYES`], both eyes in one pass (multiview).
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize, hdr: bool) {
        let mv = eye == crate::render::models::BOTH_EYES;
        for (_, s) in self.systems.iter() {
            if !s.visible {
                continue;
            }
            let Some(p) = self.pipelines.iter().find(|p| p.0 == (s.lit, s.blend, hdr, mv)) else {
                continue;
            };
            let group = match (&s.pair, mv) {
                (Some((_, group)), true) => group,
                (None, true) => continue,
                _ => &s.globals_groups[eye.min(1)],
            };
            pass.set_pipeline(&p.1);
            pass.set_bind_group(0, group, &[]);
            pass.set_bind_group(1, &s.shape_group, &[]);
            pass.set_vertex_buffer(0, s.instances.slice(..));
            pass.draw(0..6, 0..s.capacity);
        }
    }
}

/// The glow shader's globals for particles of one eye: its view and projection; the time (no
/// pulse is read for particles, so only for completeness), no sRGB encoding in the shader (the
/// eye target encodes), the texture's shape or the round falloff, "particles"; no near fade; the
/// stretch; and the lighting of `vs_lit` in that eye's VIEW space (the ambient hemisphere's up,
/// the direction the sun's light travels, its colour, the exposure).
pub(crate) fn particle_globals(camera: &EyeCamera, scene_time: f64, textured: bool, stretch: Vec2, lighting: &Lighting) -> Vec<f32> {
    let mut u = Vec::with_capacity((GLOBALS_BYTES / 4) as usize);
    u.extend_from_slice(&camera.view.to_cols_array());
    u.extend_from_slice(&camera.projection.to_cols_array());
    u.extend_from_slice(&[(scene_time % 3600.0) as f32, 0.0, if textured { 1.0 } else { 0.0 }, 1.0]);
    u.extend_from_slice(&[0.0, 0.0, stretch.x, stretch.y]);
    let up = camera.view.transform_vector3(lighting.up()).normalize_or_zero();
    let light = camera.view.transform_vector3(lighting.sun_direction).normalize_or_zero();
    u.extend_from_slice(&lighting.sky_ambient.extend(1.0).to_array());
    u.extend_from_slice(&lighting.ground_ambient.extend(1.0).to_array());
    u.extend_from_slice(&up.extend(0.0).to_array());
    u.extend_from_slice(&light.extend(0.0).to_array());
    u.extend_from_slice(&lighting.sun_color.extend(lighting.exposure).to_array());
    u
}

#[cfg(test)]
mod tests {
    use glam::{Mat4, Quat, UVec4, Vec2, Vec3, Vec4};

    use super::*;
    use crate::effects::particle_math::spawn_count;

    #[test]
    fn the_options_have_defaults_and_the_capacity_is_checked() {
        let options = ParticleSystemOptions::default();
        assert_eq!((options.capacity, options.seed, options.max_step), (1024, 1, 0.1));
        assert!(check_capacity(1).is_ok());
        assert!(check_capacity(1 << 20).is_ok());
        assert!(check_capacity(0).unwrap_err().message().contains("1 to 1048576"));
        assert!(check_capacity((1 << 20) + 1).is_err());
    }

    #[test]
    fn an_emitter_follows_a_transform() {
        let mut emitter = ParticleEmitter::default();
        emitter.place(Mat4::from_rotation_translation(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2), Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(emitter.position, Vec3::new(1.0, 2.0, 3.0));
        assert!((emitter.direction - Vec3::X).length() < 1e-5, "{}", emitter.direction);
        emitter.direction = Vec3::ZERO;
        assert_eq!(emitter.axis(), Vec3::Y);
    }

    #[test]
    fn an_emitter_packs_into_the_step_shaders_emitter_record() {
        let emitter = ParticleEmitter { shape: EmitterShape::Cone { radius: -1.0, angle: 0.4 }, position: Vec3::new(1.0, 2.0, 3.0), direction: Vec3::new(0.0, 0.0, 2.0), spread: 0.9, rate: 10.0, speed_min: 2.0, speed_max: 1.0, lifetime_min: 0.0, lifetime_max: 3.0 };
        let record = EmitterRecord::new(&emitter, Some(Vec3::new(0.0, 2.0, 3.0)), 5, 7);
        assert_eq!(record.center, Vec4::new(1.0, 2.0, 3.0, 3.0), "a cone is shape 3");
        assert_eq!(record.previous, Vec4::new(0.0, 2.0, 3.0, 0.0));
        assert_eq!(record.direction, Vec4::new(0.0, 0.0, 1.0, 0.4), "unit direction; a cone's angle is its spread");
        assert_eq!(record.shape, Vec4::ZERO, "a negative radius is 0");
        assert_eq!(record.speed_life, Vec4::new(2.0, 2.0, 1e-3, 3.0), "the ranges are kept in order");
        assert_eq!(record.spawn, UVec4::new(5, 7, 0, 0));
        let still = EmitterRecord::new(&ParticleEmitter { shape: EmitterShape::Box { half_extents: Vec3::new(1.0, -1.0, 2.0) }, ..ParticleEmitter::default() }, None, 0, 1);
        assert_eq!(still.previous, Vec4::ZERO, "no previous step: where it is now");
        assert_eq!((still.center.w, still.shape), (2.0, Vec4::new(1.0, 0.0, 2.0, 0.0)));
        assert_eq!(EmitterRecord::new(&ParticleEmitter { shape: EmitterShape::Sphere { radius: 0.5 }, ..ParticleEmitter::default() }, None, 0, 1).shape, Vec4::new(0.5, 0.0, 0.0, 0.0));
        assert_eq!(EmitterRecord::new(&ParticleEmitter::default(), None, 0, 1).direction.w, 0.3, "the spread");
        // The WGSL struct names the same fields in the same order.
        assert_eq!((std::mem::offset_of!(EmitterRecord, speed_life), std::mem::offset_of!(EmitterRecord, spawn)), (64, 80));
        assert_struct_order(include_str!("particles.wgsl"), "struct Emitter {", &["center:", "previous:", "direction:", "shape:", "speed_life:", "spawn:"]);
    }

    #[test]
    fn the_shared_settings_pack_into_the_step_shaders_uniforms() {
        let settings = ParticleSettings { acceleration: Vec3::new(0.0, -9.81, 0.0), drag: -1.0, size_at_birth: 0.3, size_at_death: -0.1, fade_out: 2.0, intensity: 3.0, opacity_at_birth: 1.5, ..ParticleSettings::default() };
        let params = particle_params(&settings, 0.016, UVec4::new(10, 20, 30, 7), UVec4::new(1024, 3, 0, 0));
        assert_eq!(params.forces, Vec4::new(0.0, -9.81, 0.0, 0.0), "no negative drag");
        assert_eq!(params.size, Vec4::new(0.3, 0.0, 1.0, 3.0));
        assert_eq!(params.birth.w, 1.0);
        assert_eq!(params.step, Vec4::new(0.016, 0.0, 0.0, 0.0));
        assert_eq!((params.spawn, params.counts), (UVec4::new(10, 20, 30, 7), UVec4::new(1024, 3, 0, 0)));
        assert_eq!((std::mem::offset_of!(ParticleParams, spawn), std::mem::offset_of!(ParticleParams, counts)), (80, 96));
        assert_struct_order(include_str!("particles.wgsl"), "struct Params {", &["forces:", "size:", "birth:", "death:", "step:", "spawn:", "counts:"]);
    }

    #[test]
    fn one_emitter_steps_exactly_as_a_system_always_has() {
        let mut emitter = ParticleEmitter { rate: 30.0, ..ParticleEmitter::default() };
        let mut states = vec![EmitterState::default()];
        let (mut carried, mut previous) = (0.0f64, None);
        for step in 0..20 {
            emitter.position = Vec3::new(step as f32 * 0.1, 0.0, 0.0);
            let burst = if step == 5 { 7 } else { 0 };
            states[0].pending_burst += burst;
            let (count, rest, _) = spawn_count(carried, emitter.rate, 1.0 / 60.0, burst, 64);
            carried = rest;
            let (ranges, records) = plan_step(&[emitter], &mut states, 1.0 / 60.0, 64);
            if count == 0 {
                assert!(ranges.is_empty() && records.is_empty());
            } else {
                assert_eq!(ranges, vec![SpawnRange { emitter: 0, first: 0, count }]);
                assert_eq!(records, vec![EmitterRecord::new(&emitter, previous, 0, count)]);
            }
            assert_eq!(states[0].carried, carried);
            previous = Some(emitter.position);
            assert_eq!(states[0].previous_position, previous);
        }
    }

    #[test]
    fn several_emitters_keep_their_own_fractions_bursts_and_trails() {
        let a = ParticleEmitter { rate: 30.0, position: Vec3::X, lifetime_max: 3.0, ..ParticleEmitter::default() };
        let b = ParticleEmitter { rate: 90.0, position: Vec3::Y, ..ParticleEmitter::default() };
        let quiet = ParticleEmitter { rate: 0.0, position: Vec3::Z, ..ParticleEmitter::default() };
        let mut states = vec![EmitterState::default(); 3];
        states[2].pending_burst = 4;
        let (ranges, records) = plan_step(&[a, b, quiet], &mut states, 1.0 / 60.0, 100);
        assert_eq!(ranges, vec![SpawnRange { emitter: 1, first: 0, count: 1 }, SpawnRange { emitter: 2, first: 1, count: 4 }]);
        assert!((states[0].carried - 0.5).abs() < 1e-6 && (states[1].carried - 0.5).abs() < 1e-6, "{:?}", states);
        assert_eq!(states[2].pending_burst, 0);
        assert_eq!((records[0].center.truncate(), records[0].spawn), (Vec3::Y, UVec4::new(0, 1, 0, 0)));
        assert_eq!((records[1].center.truncate(), records[1].spawn), (Vec3::Z, UVec4::new(1, 4, 0, 0)));
        assert_eq!(spawn_batches(&[a, b, quiet], &ranges), vec![(1, 2.0), (4, 2.0)]);
        let moved = ParticleEmitter { position: Vec3::new(0.0, 5.0, 0.0), ..b };
        let (ranges, records) = plan_step(&[a, moved, quiet], &mut states, 1.0 / 60.0, 100);
        assert_eq!(ranges, vec![SpawnRange { emitter: 0, first: 0, count: 1 }, SpawnRange { emitter: 1, first: 1, count: 2 }]);
        assert_eq!(records[0].previous.truncate(), Vec3::X);
        assert_eq!((records[1].previous.truncate(), records[1].center.truncate()), (Vec3::Y, Vec3::new(0.0, 5.0, 0.0)));
        assert_eq!(spawn_batches(&[a, moved, quiet], &ranges), vec![(1, 3.0), (2, 2.0)], "each batch with its emitter's longest life");
        let mut states = vec![EmitterState::default()];
        let (_, records) = plan_step(&[b], &mut states, 0.1, 100);
        assert_eq!(records[0].previous, records[0].center.truncate().extend(0.0));
    }

    #[test]
    fn the_stretch_is_off_by_default_and_its_terms_are_kept_in_range() {
        assert_eq!(ParticleStretch::default(), ParticleStretch { factor: 0.05, max: 4.0 });
        assert_eq!(ParticleStretch::default().shader_terms(), Vec2::new(0.05, 4.0));
        assert_eq!(ParticleStretch { factor: -1.0, max: 0.5 }.shader_terms(), Vec2::new(0.0, 1.0), "on, but never shorter than round");
        assert_eq!(ParticleStretch { factor: f32::NAN, max: f32::INFINITY }.shader_terms(), Vec2::new(0.0, 1.0));
    }

    #[test]
    fn each_eye_gets_its_own_view_and_the_lighting_in_its_view_space() {
        let lighting = Lighting { sun_direction: Vec3::new(0.0, -1.0, 0.0), sun_color: Vec3::splat(2.0), sky_ambient: Vec3::splat(0.3), ground_ambient: Vec3::splat(0.1), exposure: 0.9, ambient_up: Vec3::Y };
        let eye = |x: f32| EyeCamera::new(Mat4::from_translation(-Vec3::new(x, 1.6, 0.0)), Mat4::IDENTITY);
        let (left, right) = (particle_globals(&eye(-0.032), 1.0, false, Vec2::ZERO, &lighting), particle_globals(&eye(0.032), 1.0, true, Vec2::new(0.05, 4.0), &lighting));
        assert_eq!(left.len() * 4, GLOBALS_BYTES as usize);
        assert_ne!(left[12], right[12], "each eye's own view translation");
        assert_eq!(&left[32..36], &[1.0, 0.0, 0.0, 1.0], "time, no shader encoding, round, particles");
        assert_eq!(&right[32..40], &[1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.05, 4.0], "textured; the stretch");
        assert_eq!(&left[48..52], &[0.0, 1.0, 0.0, 0.0], "up in view space of a level eye");
        assert_eq!(&left[52..56], &[0.0, -1.0, 0.0, 0.0], "the light travels down");
        assert_eq!(&left[56..60], &[2.0, 2.0, 2.0, 0.9], "colour and exposure");
    }

    #[test]
    fn the_step_shader_and_the_drawing_shader_validate() {
        for source in [include_str!("particles.wgsl"), include_str!("glow.wgsl")] {
            let module = naga::front::wgsl::parse_str(source).expect("parses");
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).expect("validates");
        }
    }

    fn assert_struct_order(wgsl: &str, header: &str, order: &[&str]) {
        let start = wgsl.find(header).expect("the struct");
        let body = &wgsl[start..start + wgsl[start..].find("};").expect("its end")];
        let mut at = 0;
        for name in order {
            let found = body[at..].find(&format!("    {name}")).unwrap_or_else(|| panic!("{name} in order"));
            at += found + name.len();
        }
    }
}
