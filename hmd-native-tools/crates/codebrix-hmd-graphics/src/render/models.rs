//! The model renderer: models on the GPU, their instances, levels of detail, animation players,
//! the ground and the sky, `prepare` (animation, culling, level of detail, the instance records
//! and joint matrices, uploads) and the draws of one eye.
//!
//! THE STEREO SCHEME: everything that does not depend on the eye is done ONCE per frame in
//! [`ModelRenderer::prepare`] - players advanced and sampled, instances culled against the UNION
//! of both eyes' frusta (an instance either eye sees is drawn in both), levels of detail chosen
//! from the point between the eyes, the instance records and joint matrices uploaded - and each
//! eye's pass then only binds that eye's frame uniforms (its view-projection and position) and
//! replays the same draws. The draws are grouped per model and distance band (10, 22 and 40 m
//! from the eyes) and drawn near to far, so early depth testing rejects what nearer things hide
//! (the forest's foliage overdraw); vertices are packed to 32 bytes (+12 for skinning) and
//! instance records to 64, because vertex fetch limits the development GPU (an Intel UHD 770:
//! about 5 ns per triangle per eye pass).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec3};

use super::gpu::{FRAME_BYTES, MATERIAL_FLOATS, GpuMaterial, GpuMeshNode, GpuModel, GpuPrimitive, GpuTexture, INSTANCE_BYTES, PipelineKey, Pipelines, create_sampler, pack_f16x2, pack_skin, pack_vertex, push_rows, solid_texture, upload_texture};
use crate::animation::{AnimationPlayer, PlayerData, Pose, PoseSource, PoseTarget};
use crate::bounds::Aabb;
use crate::data::{MaterialAlphaMode, ModelData, ModelMaterial, NodeTransform, SamplerInfo};
use crate::error::GraphicsError;
use crate::ids::{GroundId, InstanceId, ModelId, Slots};
use crate::settings::{EyeCamera, Fog, FrameStats, GroundSettings, InstanceLook, Lighting, LodLevel, QualitySettings, SkyMode, SkySettings, ToneMapOperator};

/// What the model renderer draws into, fixed when it is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RendererOptions {
    /// The colour format of the eye targets (the runtime's eye textures: `Rgba8UnormSrgb`).
    pub color_format: wgpu::TextureFormat,
    /// The depth format of the depth buffer (`Depth32Float`).
    pub depth_format: wgpu::TextureFormat,
    /// Samples per pixel: 1 (no multisampling) or 4 (4x MSAA, resolved into the eye target;
    /// alpha-tested foliage then uses alpha-to-coverage for smooth edges).
    pub sample_count: u32,
    /// The anisotropic filtering of model and ground textures (1: off; up to 16). Default 4: on
    /// the development GPU 8 cost the forest about 15 % more GPU time than 1, most of it on the
    /// ground seen at a grazing angle.
    pub max_anisotropy: u16,
}

impl Default for RendererOptions {
    fn default() -> RendererOptions {
        RendererOptions { color_format: wgpu::TextureFormat::Rgba8UnormSrgb, depth_format: wgpu::TextureFormat::Depth32Float, sample_count: 1, max_anisotropy: 4 }
    }
}

/// One animation clip of a model.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationInfo {
    /// The clip's name in the file.
    pub name: Option<String>,
    /// Its length in seconds.
    pub duration: f32,
}

/// What a model is: its size, clips and nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    /// The model's name.
    pub name: String,
    /// Model-space bounds in the rest pose.
    pub bounds: Aabb,
    /// Model-space bounds over the rest pose and every clip (what culling uses).
    pub animated_bounds: Aabb,
    /// Triangles per instance (the first level's, for a level-of-detail model).
    pub triangles: u64,
    /// The animation clips (index = clip number for the player).
    pub animations: Vec<AnimationInfo>,
    /// The node names (index = node).
    pub nodes: Vec<Option<String>>,
    /// The bytes of the model's textures on the GPU (textures shared with other models
    /// included).
    pub texture_bytes: u64,
    /// For a level-of-detail model: its levels.
    pub lod: Option<Vec<LodLevel>>,
    /// What the loader left out or approximated.
    pub warnings: Vec<String>,
}

pub(crate) enum ModelEntry {
    /// Being made on the loading thread: instances wait (they are not drawn yet).
    Pending,
    /// The load failed (the error was reported as an event); instances are never drawn.
    Failed,
    Mesh(Box<GpuModel>, ModelInfo),
    /// `hysteresis` metres around each switch distance (hard switches), or - with a `fade_band`
    /// above 0, a fraction of each switching distance - cross-fades with dithered levels.
    Lod { levels: Vec<LodLevel>, hysteresis: f32, fade_band: f32, info: ModelInfo },
}

/// One instance's animation player and the pose it writes.
pub(crate) struct PlayerSlot {
    pub(crate) data: PlayerData,
    pub(crate) locals: Vec<NodeTransform>,
    pub(crate) weights: Vec<f32>,
    pub(crate) posed: bool,
    pub(crate) version: u64,
    /// For a level-of-detail model drawn with a level other than the first: that level's model,
    /// a scratch player and the pose it gives.
    mirror: Option<(ModelId, PlayerData, Vec<NodeTransform>, Vec<f32>)>,
}

/// One live instance.
pub(crate) struct Slot {
    pub(crate) model: ModelId,
    pub(crate) transform: Mat4,
    pub(crate) look: InstanceLook,
    pub(crate) visible: bool,
    /// Level of detail: the level drawn last frame.
    lod_level: usize,
    /// The model-space node matrices of the last pose drawn (None: the rest pose).
    pub(crate) last_pose: Option<Vec<Mat4>>,
    pub(crate) player: Option<PlayerSlot>,
    /// Pose overrides: nodes whose local transform the application set; they replace what the
    /// clips give those nodes, every frame, until cleared.
    pub(crate) overrides: Vec<(usize, NodeTransform)>,
    /// Per node of the pose model: hidden by the application (empty: none hidden). A hidden
    /// node's parts, and those of its descendants, are not drawn.
    pub(crate) hidden_nodes: Vec<bool>,
    /// Multiplies the emission of the instance's materials (1: as the materials say).
    pub(crate) emissive_strength: f32,
    /// Never culled against the eyes' views (still subject to the draw distance).
    pub(crate) never_cull: bool,
    /// Drawn into the shadow maps.
    pub(crate) casts_shadows: bool,
    /// Shadows fall on it.
    pub(crate) receives_shadows: bool,
    /// Morph-weight overrides: per node, the weights the application set; they replace the
    /// clips' (and the defaults') weights of that node's mesh every frame until cleared.
    pub(crate) morph_overrides: Vec<(usize, Vec<f32>)>,
    /// Level of detail with a fade band: the distance followed (hysteresis) and what was drawn.
    lod_followed: Option<f32>,
    pub(crate) lod_state: crate::settings::LodState,
}

/// The record word's flag: the instance does not receive shadows (bit 21 of the joint-base word,
/// `flags` bit 0 in model.wgsl).
const NO_SHADOW_RECEIVING: u32 = 1 << 21;

/// The joint base's bits of a record's last word (model.wgsl `JOINT_BASE_MASK`).
const JOINT_BASE_MASK: u32 = (1 << 21) - 1;

/// A fading level's dither code bits in a record's last word, and the code's flag of the level
/// coming in (the farther one).
const DITHER_BITS: u32 = 0x3FF << 22;
const INCOMING_BITS: u32 = 0x100 << 22;

/// How far away an additional directional light is placed as a point light, metres.
const DIRECTIONAL_DISTANCE: f32 = 100_000.0;

/// The steps of a level-of-detail fade (the managed side's `LodDither.Steps`).
const DITHER_STEPS: u32 = 64;

/// A fading level's dither code in a record's joint-base word (bits 22-31; model.wgsl
/// `dither_keeps`): 0x100 | step for the level coming in, 0x200 | step for the level going out.
fn dither_bits(incoming: bool, step: u32) -> u32 {
    let step = step.min(DITHER_STEPS);
    let code = if incoming { if step == DITHER_STEPS { 0 } else { 0x100 | step } } else if step == 0 { 0 } else { 0x200 | step };
    code << 22
}

/// The distance a faded level-of-detail instance follows: the eyes' distance, or the earlier
/// followed distance moved only as far as needed to stay within `slack` (a fraction) of it (the
/// managed side's `LodInstance.FollowDistance`).
fn follow_distance(previous: Option<f32>, distance: f32, slack: f32) -> f32 {
    let slack = if slack.is_finite() { slack.clamp(0.0, 0.5) } else { 0.0 };
    match previous {
        Some(p) if p.is_finite() && distance.is_finite() => p.clamp(distance * (1.0 - slack), distance * (1.0 + slack)),
        _ => distance,
    }
}

/// The levels drawn at `distance` (already followed) with a fade band of `fade_band` (0..1) of
/// each switching distance (the managed side's `LodInstance.ChooseLevels`): progress in steps
/// of 1/64.
pub(crate) fn choose_faded(max_distances: &[f32], fade_band: f32, scale: f32, distance: f32) -> crate::settings::LodState {
    use crate::settings::LodState;
    let band = if fade_band.is_finite() { fade_band.clamp(0.0, 1.0) } else { 0.0 };
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let mut previous_end = 0.0f32;
    for (level, max) in max_distances.iter().enumerate() {
        let end = max * scale;
        if distance < end {
            if band == 0.0 || end.is_infinite() {
                return LodState::Whole(level);
            }
            let start = (end * (1.0 - band)).max(previous_end);
            if distance < start || end <= start {
                return LodState::Whole(level);
            }
            let step = ((distance - start) / (end - start) * DITHER_STEPS as f32).round() as u32;
            let to = (level + 1 < max_distances.len()).then_some(level + 1);
            if step == 0 {
                return LodState::Whole(level);
            }
            if step >= DITHER_STEPS {
                return match to {
                    Some(t) => LodState::Whole(t),
                    None => LodState::BeyondCutOff,
                };
            }
            return LodState::Fading { level, next: to, progress: step as f32 / DITHER_STEPS as f32 };
        }
        previous_end = end;
    }
    LodState::BeyondCutOff
}

/// True when `node` or one of its ancestors is hidden.
fn node_hidden(nodes: &[crate::data::ModelNode], hidden: &[bool], node: usize) -> bool {
    let mut at = Some(node);
    // The parent chain is short; a malformed cycle is cut by the node count.
    for _ in 0..nodes.len() {
        let Some(n) = at else {
            return false;
        };
        if hidden.get(n).copied().unwrap_or(false) {
            return true;
        }
        at = nodes.get(n).and_then(|x| x.parent);
    }
    false
}

/// One draw of an eye pass.
#[derive(Clone, Copy, Debug)]
struct Draw {
    /// The distance band (front to back across models: see `distance_band`).
    band: u8,
    pipeline: usize,
    /// The depth pre-pass pipeline (opaque and alpha-tested draws, with the pre-pass on).
    prepass: Option<usize>,
    /// The one-pass (multiview) twins of `pipeline` and `prepass` (`NO_PIPELINE` while the
    /// scene does not prepare multiview).
    pipeline_mv: usize,
    prepass_mv: usize,
    model: ModelId,
    material: u32,
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    first_instance: u32,
    instance_count: u32,
}

/// A draw's pipeline index that names no pipeline (no multiview twin was made).
const NO_PIPELINE: usize = usize::MAX;

/// The `eye` of the draw calls that records the ONE pass drawing both eyes (multiview).
pub(crate) const BOTH_EYES: usize = 2;

/// The distance band an instance is drawn in: instances are drawn band by band, near to far,
/// each band instanced per model (the band edges, in metres from the eyes, are 10, 22 and 40).
pub(crate) fn distance_band(distance: f32) -> u8 {
    if distance < 10.0 {
        0
    } else if distance < 22.0 {
        1
    } else if distance < 40.0 {
        2
    } else {
        3
    }
}

/// A part of a primitive: first index, index count, mesh-space bounds.
type Chunk = (u32, u32, Aabb);

/// Primitives with at least this many triangles are cut into spatial chunks (measured on the
/// temples: below this, the extra draws cost more than the culling saves).
const CHUNK_TRIANGLES: u32 = 6000;

/// Regroups a primitive's triangles by a 4 x 4 grid over its bounds (x and z, by triangle
/// centre) and returns the non-empty cells as (first index, index count, bounds).
fn split_into_chunks(vertices: &[crate::data::ModelVertex], indices: &mut [u32], primitive: &crate::data::ModelPrimitive) -> Vec<Chunk> {
    const GRID: usize = 4;
    let (first, count) = (primitive.first_index as usize, primitive.index_count as usize);
    let base = primitive.base_vertex as usize;
    let (min, max) = (primitive.bounds_min, primitive.bounds_max);
    let size = (max - min).max(Vec3::splat(1e-6));
    let triangles: Vec<[u32; 3]> = indices[first..first + count].as_chunks::<3>().0.to_vec();
    let mut cells: Vec<Vec<[u32; 3]>> = vec![Vec::new(); GRID * GRID];
    for triangle in triangles {
        let centre = triangle.iter().map(|i| vertices[base + *i as usize].position).sum::<Vec3>() / 3.0;
        let cell = |value: f32, low: f32, extent: f32| (((value - low) / extent * GRID as f32) as usize).min(GRID - 1);
        cells[cell(centre.z, min.z, size.z) * GRID + cell(centre.x, min.x, size.x)].push(triangle);
    }
    let mut out = Vec::new();
    let mut at = first;
    for cell in cells.into_iter().filter(|c| !c.is_empty()) {
        let mut bounds = Aabb::EMPTY;
        for triangle in &cell {
            for i in triangle {
                bounds = bounds.including(vertices[base + *i as usize].position);
                indices[at] = *i;
                at += 1;
            }
        }
        out.push(((at - cell.len() * 3) as u32, (cell.len() * 3) as u32, bounds));
    }
    out
}

/// The level of detail with hysteresis: the number of level boundaries `distance` is past
/// (`boundaries[i]` is level i's maximum distance). Each boundary is moved by half the
/// hysteresis band AWAY from the level drawn now, so an instance at a boundary does not flicker.
/// A result equal to `boundaries.len()` means beyond the last level (not drawn).
pub(crate) fn choose_level(current: usize, distance: f32, boundaries: &[f32], hysteresis: f32) -> usize {
    let half = hysteresis * 0.5;
    boundaries.iter().enumerate().filter(|&(i, &b)| if current <= i { distance > b + half } else { distance >= b - half }).count()
}

/// What is bound while an eye pass is recorded.
#[derive(Default)]
struct DrawState {
    /// The one-pass (multiview) pipelines are recorded.
    multiview: bool,
    pipeline: Option<usize>,
    model: Option<ModelId>,
    material: Option<u32>,
}

struct Ground {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    bind_group: wgpu::BindGroup,
    /// Keeps the ground's textures alive.
    _textures: Vec<Arc<GpuTexture>>,
}

/// The half-size of an endless ground's square (metres): it follows the eyes, and reaches past
/// the eye projection's far plane (400 m), so no edge is ever seen.
const ENDLESS_GROUND_HALF_SIZE: f32 = 420.0;

pub(crate) struct ModelRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub(crate) options: RendererOptions,
    pub(crate) lighting: Lighting,
    pub(crate) fog: Fog,
    pub(crate) sky: SkySettings,
    pub(crate) tone: ToneMapOperator,
    pub(crate) quality: QualitySettings,
    pub(crate) stats: FrameStats,
    pub(crate) pipelines: Pipelines,
    pub(crate) builder: ModelBuilder,
    pub(crate) models: Slots<ModelId, ModelEntry>,
    /// Per model: its own draw distance (the nearer of it and the quality setting is used).
    pub(crate) draw_distances: HashMap<ModelId, f32>,
    pub(crate) slots: Slots<InstanceId, Slot>,
    textures: HashMap<String, Arc<GpuTexture>>,
    frame_buffers: [wgpu::Buffer; 2],
    frame_groups: [wgpu::BindGroup; 2],
    /// Multiview: both eyes' frame blocks in one buffer (`array<Frame, 2>`) and its group (made
    /// with the first multiview frame).
    frame_pair: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    /// Multiview: prepare the one-pass twins of this frame's pipelines and the frame pair (set by
    /// the scene before `prepare`).
    pub(crate) multiview: bool,
    /// Multiview: both eyes' hidden-area masks in one buffer (each vertex with its eye in z),
    /// and each eye's triangles it is made of.
    mask_pair: Option<(wgpu::Buffer, u32)>,
    mask_triangles: [Vec<glam::Vec2>; 2],
    instance_buffer: wgpu::Buffer,
    joint_buffer: wgpu::Buffer,
    draws: Vec<Draw>,
    blended: Vec<Draw>,
    grounds: Slots<GroundId, Ground>,
    active_ground: Option<GroundId>,
    /// Per eye: the hidden-area mask's vertex buffer and vertex count.
    masks: [Option<(wgpu::Buffer, u32)>; 2],
    /// The scene time of the last `prepare` (for the players' step).
    last_time: Option<f64>,
    /// (instance, state id, clip) of the once-clips that finished in the last `prepare`.
    pub(crate) finished: Vec<(InstanceId, u32, usize)>,
    /// Per record: (morph weight base, target count), the instance stream of morphed draws.
    morph_record_buffer: wgpu::Buffer,
    /// Every record's morph weights (frame group binding 2).
    morph_weight_buffer: wgpu::Buffer,
    /// The frame's local lights (frame group binding 3).
    lights_buffer: wgpu::Buffer,
    /// The image-based light (frame group bindings 7 to 10).
    pub(crate) image: ImageLightGpu,
    /// The environment skybox shown instead of the gradient sky.
    pub(crate) skybox: Option<SkyboxGpu>,
    /// The eye passes draw into the HDR path's half-float target.
    pub(crate) hdr: bool,
    /// This frame's ground variant (1 local lights, 2 shadows, 4 image light).
    ground_bits: usize,
    /// Shadow maps and passes (frame group bindings 4 to 6).
    pub(crate) shadow: ShadowGpu,
    pub(crate) shadow_settings: crate::render::shadows::ShadowSettings,
    /// The scene's local lights, and how many lights (directional and local) the last frame
    /// shades.
    pub(crate) local_lights: Vec<crate::lighting::LocalLight>,
    /// Directional lights besides the sun (shaded through the local lights' block).
    pub(crate) directional_lights: Vec<crate::lighting::DirectionalLight>,
    light_count: u32,
    /// Keep CPU copies of this frame's light and shadow blocks (set while water is drawn: the
    /// water shader reads the same lights and the sun's cascades from its own uniforms).
    pub(crate) keep_shading_numbers: bool,
    /// This frame's local-light block (as the lights buffer: count vec4, then 16 lights of four
    /// vec4; empty: none) and shadow block (None: no shadows), when kept.
    pub(crate) lights_numbers: Vec<f32>,
    pub(crate) shadow_numbers: Option<Vec<f32>>,
    // Scratch, kept between frames.
    records: Vec<f32>,
    joint_data: Vec<f32>,
    morph_records: Vec<u32>,
    morph_data: Vec<f32>,
}

fn buffer(device: &wgpu::Device, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: size.max(16), usage, mapped_at_creation: false })
}

pub(crate) fn buffer_with(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let padded = (bytes.len() as u64).div_ceil(4) * 4;
    let b = buffer(device, label, padded, usage | wgpu::BufferUsages::COPY_DST);
    if !bytes.is_empty() {
        let mut data = bytes.to_vec();
        data.resize(padded as usize, 0);
        // In pieces (see `upload_levels`: large writes from a loading thread held the queue's lock
        // long enough to make the render thread miss a refresh).
        for (i, piece) in data.chunks(super::gpu::UPLOAD_CHUNK).enumerate() {
            queue.write_buffer(&b, (i * super::gpu::UPLOAD_CHUNK) as u64, piece);
        }
    }
    b
}

/// The buffers of the frame bind group (group 0 of every model, ground and sky pipeline).
struct FrameBuffers<'a> {
    frame: &'a wgpu::Buffer,
    joints: &'a wgpu::Buffer,
    weights: &'a wgpu::Buffer,
    lights: &'a wgpu::Buffer,
    shadow_block: &'a wgpu::Buffer,
    shadow_maps: &'a wgpu::TextureView,
    shadow_sampler: &'a wgpu::Sampler,
    image: &'a ImageLightGpu,
}

/// The image-based light's bindings (frame group 7 to 10): an environment's irradiance and
/// prefiltered cubes, the BRDF table and the sampler, or 1 x 1 stand-ins.
pub(crate) struct ImageLightGpu {
    pub(crate) irradiance: wgpu::TextureView,
    pub(crate) prefiltered: wgpu::TextureView,
    pub(crate) lut: wgpu::TextureView,
    pub(crate) sampler: wgpu::Sampler,
    /// (intensity, rotation, the prefiltered map's last mip) while an environment lights.
    pub(crate) on: Option<(f32, f32, f32)>,
}

/// The skybox drawn instead of the gradient sky: its group 1 and parameter buffer.
pub(crate) struct SkyboxGpu {
    pub(crate) group: wgpu::BindGroup,
}

/// A 1 x 1 cube of half floats (the stand-in for an environment's cubes).
pub(crate) fn stand_in_cube(device: &wgpu::Device) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("codebrix-hmd-graphics stand-in cube"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

/// The lights and shadow resources the lit meshes share with the models (see
/// [`ModelRenderer::shared_shading`]).
pub(crate) struct SharedShading<'a> {
    pub(crate) lights: &'a wgpu::Buffer,
    pub(crate) light_count: u32,
    pub(crate) shadow_block: &'a wgpu::Buffer,
    pub(crate) shadow_maps: &'a wgpu::TextureView,
    pub(crate) dummy_maps: &'a wgpu::TextureView,
    pub(crate) shadow_sampler: &'a wgpu::Sampler,
    pub(crate) epoch: u64,
    pub(crate) views: &'a [(u32, Mat4)],
    /// The eye passes draw into the HDR target.
    pub(crate) hdr: bool,
}

/// Bytes of the shadow block (`Shadows` in model.wgsl): four vec4 and eight matrices.
const SHADOW_BLOCK_BYTES: u64 = 4 * 16 + 8 * 64 + 3 * 16;

/// The shadow maps and what drawing them needs (render/shadows.rs).
pub(crate) struct ShadowGpu {
    block: wgpu::Buffer,
    /// A 1 x 1 depth array: bound while there are no maps, and in the shadow passes themselves
    /// (a map cannot be sampled in the pass that writes it).
    dummy: wgpu::TextureView,
    sampler: wgpu::Sampler,
    /// The map array (size, texture, array view, one view per layer), made on first use.
    maps: Option<(u32, wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>)>,
    /// Per shadow layer: its frame uniforms and bind group (the eye's block with the light's
    /// view-projection).
    view_buffers: Vec<wgpu::Buffer>,
    view_groups: Vec<wgpu::BindGroup>,
    /// This frame's shadow passes: (layer, draws).
    passes: Vec<(u32, Vec<Draw>)>,
    /// This frame's shadow views: (layer, view-projection), for the mesh renderer's casters.
    pub(crate) views: Vec<(u32, Mat4)>,
    /// Counts the frame bind groups made (the mesh renderer remakes its own when it changes).
    pub(crate) epoch: u64,
    /// True once this frame's passes were recorded.
    recorded: bool,
}

fn frame_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, b: FrameBuffers<'_>) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("codebrix-hmd-graphics models frame"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: b.frame.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: b.joints.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: b.weights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: b.lights.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: b.shadow_block.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(b.shadow_maps) },
            wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(b.shadow_sampler) },
            wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&b.image.irradiance) },
            wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&b.image.prefiltered) },
            wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&b.image.lut) },
            wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::Sampler(&b.image.sampler) },
        ],
    })
}

/// A depth array texture of `layers` layers of `size` texels, its array view and one view per
/// layer.
fn depth_array(device: &wgpu::Device, size: u32, layers: u32) -> (wgpu::Texture, wgpu::TextureView, Vec<wgpu::TextureView>) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("codebrix-hmd-graphics shadow maps"),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: super::gpu::SHADOW_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let array = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    let layer_views = (0..layers).map(|l| texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: l, array_layer_count: Some(1), ..Default::default() })).collect();
    (texture, array, layer_views)
}

/// Bytes of the local-light block: a count and 16 lights of four vec4 each.
const LIGHTS_BYTES: u64 = 16 + 16 * 64;

impl ModelRenderer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, options: RendererOptions) -> ModelRenderer {
        let options = RendererOptions { sample_count: if options.sample_count >= 4 { 4 } else { 1 }, ..options };
        let pipelines = Pipelines::new(device, options.color_format, options.depth_format, options.sample_count);
        let frame_buffers = [0, 1].map(|_| buffer(device, "codebrix-hmd-graphics models frame", FRAME_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST));
        let joint_buffer = buffer(device, "codebrix-hmd-graphics models joints", 48 * 1024, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let morph_weight_buffer = buffer(device, "codebrix-hmd-graphics models morph weights", 256, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
        let lights_buffer = buffer(device, "codebrix-hmd-graphics models lights", LIGHTS_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let shadow_block = buffer(device, "codebrix-hmd-graphics shadows", SHADOW_BLOCK_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let (_dummy_texture, dummy, _) = depth_array(device, 1, 1);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics shadows"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, compare: Some(wgpu::CompareFunction::LessEqual), ..Default::default() });
        let cube = stand_in_cube(device);
        let image = ImageLightGpu { irradiance: cube.clone(), prefiltered: cube, lut: solid_texture(device, queue, "stand-in table", [255; 4], false).view, sampler: shadow_sampler_plain(device), on: None };
        let frame_groups = [0, 1].map(|i| frame_group(device, &pipelines.frame_layout, FrameBuffers { frame: &frame_buffers[i], joints: &joint_buffer, weights: &morph_weight_buffer, lights: &lights_buffer, shadow_block: &shadow_block, shadow_maps: &dummy, shadow_sampler: &shadow_sampler, image: &image }));
        let shadow = ShadowGpu { block: shadow_block, dummy, sampler: shadow_sampler, maps: None, view_buffers: Vec::new(), view_groups: Vec::new(), passes: Vec::new(), views: Vec::new(), epoch: 0, recorded: true };
        let white = Arc::new(solid_texture(device, queue, "white", [255; 4], false));
        let white_srgb = Arc::new(solid_texture(device, queue, "white", [255; 4], true));
        let flat_normal = Arc::new(solid_texture(device, queue, "flat normal", [128, 128, 255, 255], false));
        let builder = ModelBuilder {
            device: device.clone(),
            queue: queue.clone(),
            material_layout: pipelines.material_layout.clone(),
            white,
            white_srgb,
            flat_normal,
            anisotropy: options.max_anisotropy,
            factory: pipelines.factory.clone(),
            morph_layout: pipelines.morph_layout.clone(),
        };
        ModelRenderer {
            builder,
            device: device.clone(),
            queue: queue.clone(),
            options,
            lighting: Lighting::default(),
            fog: Fog::default(),
            sky: SkySettings::default(),
            tone: ToneMapOperator::Filmic,
            quality: QualitySettings::default(),
            stats: FrameStats::default(),
            pipelines,
            models: Slots::default(),
            draw_distances: HashMap::new(),
            slots: Slots::default(),
            textures: HashMap::new(),
            frame_buffers,
            frame_groups,
            frame_pair: None,
            multiview: false,
            mask_pair: None,
            mask_triangles: [Vec::new(), Vec::new()],
            instance_buffer: buffer(device, "codebrix-hmd-graphics models instances", INSTANCE_BYTES * 1024, wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST),
            joint_buffer,
            draws: Vec::new(),
            blended: Vec::new(),
            grounds: Slots::default(),
            active_ground: None,
            masks: [None, None],
            last_time: None,
            finished: Vec::new(),
            morph_record_buffer: buffer(device, "codebrix-hmd-graphics models morph records", 8 * 1024, wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST),
            morph_weight_buffer,
            lights_buffer,
            image,
            skybox: None,
            hdr: false,
            ground_bits: 0,
            shadow,
            shadow_settings: crate::render::shadows::ShadowSettings::default(),
            local_lights: Vec::new(),
            directional_lights: Vec::new(),
            light_count: 0,
            keep_shading_numbers: false,
            lights_numbers: Vec::new(),
            shadow_numbers: None,
            records: Vec::new(),
            joint_data: Vec::new(),
            morph_records: Vec::new(),
            morph_data: Vec::new(),
        }
    }

    // ----------------------------------------------------------------------------- models

    fn texture_for(&mut self, data: &Arc<crate::data::TextureData>) -> Arc<GpuTexture> {
        let key = match &data.address {
            Some(address) => format!("{address}|{}|{}x{}", data.srgb, data.base.width, data.base.height),
            None => format!("{:p}", Arc::as_ptr(data)),
        };
        if let Some(texture) = self.textures.get(&key) {
            return texture.clone();
        }
        let texture = Arc::new(upload_texture(&self.device, &self.queue, data));
        self.textures.insert(key, texture.clone());
        texture
    }

    /// Uploads a model on this thread (blocking) and adds it.
    pub(crate) fn add_model(&mut self, source: &ModelData) -> ModelId {
        let builder = self.builder.clone();
        let (model, info, keys) = builder.build(source, &mut |t| self.texture_for(t));
        for key in keys {
            self.pipelines.get(&self.device, key);
        }
        self.models.insert(ModelEntry::Mesh(Box::new(model), info))
    }

    /// A model whose GPU data a loading thread is making ([`ModelRenderer::complete_model`]
    /// fills it in).
    pub(crate) fn reserve_model(&mut self) -> ModelId {
        self.models.insert(ModelEntry::Pending)
    }

    /// Fills in a reserved model with what a loading thread made (its pipelines already made),
    /// or marks it failed. False when the model was removed meanwhile.
    pub(crate) fn complete_model(&mut self, id: ModelId, made: Result<super::PreparedModel, GraphicsError>) -> bool {
        let Some(entry) = self.models.get_mut(id) else {
            return false;
        };
        match made {
            Ok(prepared) => {
                for (key, pipeline) in prepared.pipelines {
                    self.pipelines.insert(key, pipeline);
                }
                *entry = ModelEntry::Mesh(Box::new(prepared.model), prepared.info);
            }
            Err(_) => *entry = ModelEntry::Failed,
        }
        true
    }

    pub(crate) fn create_lod_model(&mut self, levels: &[LodLevel], hysteresis: f32, fade_band: f32) -> Result<ModelId, GraphicsError> {
        if levels.is_empty() {
            return Err(GraphicsError::new("A level-of-detail model needs at least one level."));
        }
        if levels.windows(2).any(|w| w[1].max_distance < w[0].max_distance) {
            return Err(GraphicsError::new("The levels of a level-of-detail model must be ordered by their maximum distance, nearest first."));
        }
        let mut info: Option<ModelInfo> = None;
        for level in levels {
            let level_info = match self.models.get(level.model) {
                Some(ModelEntry::Mesh(_, level_info)) => level_info,
                Some(ModelEntry::Pending) => return Err(GraphicsError::new("A level of a level-of-detail model is still loading: make the level-of-detail model when its levels are ready (the model-ready event).")),
                _ => return Err(GraphicsError::new("Each level of a level-of-detail model must be a model added before (not a level-of-detail model, not a removed one).")),
            };
            info = Some(match info {
                None => level_info.clone(),
                Some(first) => ModelInfo { bounds: first.bounds.union(&level_info.bounds), animated_bounds: first.animated_bounds.union(&level_info.animated_bounds), ..first },
            });
        }
        let mut info = info.expect("at least one level");
        info.name = levels.iter().filter_map(|l| self.model_info(l.model).map(|i| i.name.clone())).collect::<Vec<_>>().join(" / ");
        info.lod = Some(levels.to_vec());
        info.warnings = Vec::new();
        Ok(self.models.insert(ModelEntry::Lod { levels: levels.to_vec(), hysteresis: hysteresis.max(0.0), fade_band: if fade_band.is_finite() { fade_band.clamp(0.0, 1.0) } else { 0.0 }, info }))
    }

    pub(crate) fn model_info(&self, model: ModelId) -> Option<&ModelInfo> {
        match self.models.get(model)? {
            ModelEntry::Mesh(_, info) | ModelEntry::Lod { info, .. } => Some(info),
            _ => None,
        }
    }

    pub(crate) fn is_ready(&self, model: ModelId) -> bool {
        matches!(self.models.get(model), Some(ModelEntry::Mesh(..)) | Some(ModelEntry::Lod { .. }))
    }

    pub(crate) fn remove_model(&mut self, model: ModelId) -> bool {
        if self.models.remove(model).is_none() {
            return false;
        }
        self.draw_distances.remove(&model);
        let doomed: Vec<InstanceId> = self.slots.iter().filter(|(_, s)| s.model == model).map(|(id, _)| id).collect();
        for id in doomed {
            self.slots.remove(id);
        }
        // Textures no model uses any more are freed.
        self.textures.retain(|_, t| Arc::strong_count(t) > 1);
        true
    }

    fn gpu_model(&self, model: ModelId) -> Option<&GpuModel> {
        match self.models.get(model)? {
            ModelEntry::Mesh(m, _) => Some(m),
            _ => None,
        }
    }

    /// The model whose nodes an instance's player poses: the model itself, or the first level
    /// of a level-of-detail model.
    pub(crate) fn pose_model(&self, model: ModelId) -> Option<ModelId> {
        match self.models.get(model)? {
            ModelEntry::Mesh(..) => Some(model),
            ModelEntry::Lod { levels, .. } => Some(levels[0].model),
            _ => None,
        }
    }

    // -------------------------------------------------------------------------- instances

    pub(crate) fn create_instance(&mut self, model: ModelId, transform: Mat4) -> InstanceId {
        self.slots.insert(Slot {
            model,
            transform,
            look: InstanceLook::default(),
            visible: true,
            lod_level: 0,
            last_pose: None,
            player: None,
            overrides: Vec::new(),
            hidden_nodes: Vec::new(),
            emissive_strength: 1.0,
            never_cull: false,
            casts_shadows: true,
            receives_shadows: true,
            morph_overrides: Vec::new(),
            lod_followed: None,
            lod_state: crate::settings::LodState::NotDrawn,
        })
    }

    /// Shows or hides node `node` of an instance (and its descendants' parts). False for an
    /// unknown instance or node.
    pub(crate) fn set_node_visible(&mut self, id: InstanceId, node: usize, visible: bool) -> bool {
        let Some(model) = self.slots.get(id).and_then(|s| self.pose_model(s.model)).and_then(|m| self.gpu_model(m)) else {
            return false;
        };
        let count = model.data.nodes.len();
        if node >= count {
            return false;
        }
        let slot = self.slots.get_mut(id).expect("checked");
        if slot.hidden_nodes.is_empty() {
            if visible {
                return true;
            }
            slot.hidden_nodes = vec![false; count];
        }
        slot.hidden_nodes[node] = !visible;
        if slot.hidden_nodes.iter().all(|h| !h) {
            slot.hidden_nodes.clear();
        }
        true
    }

    /// Sets (Some) or clears (None) a pose override of node `node` of an instance. False for an
    /// unknown instance or node.
    pub(crate) fn set_pose_override(&mut self, id: InstanceId, node: usize, local: Option<NodeTransform>) -> bool {
        let Some(count) = self.slots.get(id).and_then(|s| self.pose_model(s.model)).and_then(|m| self.gpu_model(m)).map(|m| m.data.nodes.len()) else {
            return false;
        };
        if node >= count {
            return false;
        }
        let slot = self.slots.get_mut(id).expect("checked");
        slot.overrides.retain(|(n, _)| *n != node);
        if let Some(local) = local {
            slot.overrides.push((node, local));
        }
        true
    }

    /// Changes the texture-coordinate transform of slot `kind` of material `material` of a
    /// model (C#: `Model.SetMaterialTextureTransform`), for every instance of it. The material
    /// draws with per-slot transforms from then on. False for an unknown model or material.
    pub(crate) fn set_material_texture_transform(&mut self, model: ModelId, material: usize, kind: crate::data::ModelTextureKind, transform: [f32; 6]) -> bool {
        let queue = self.queue.clone();
        let Some(ModelEntry::Mesh(model, _)) = self.models.get_mut(model) else {
            return false;
        };
        let Some(m) = model.materials.get_mut(material) else {
            return false;
        };
        let rows = slot_rows(&transform);
        use crate::data::ModelTextureKind as K;
        let at = match kind {
            K::BaseColor => 12,
            K::MetallicRoughness => 24,
            K::Normal => 32,
            K::Occlusion => 40,
            K::Emissive => 48,
        };
        m.floats[at..at + 8].copy_from_slice(&rows);
        m.slot_uv = true;
        queue.write_buffer(&m.uniform, 0, bytemuck::cast_slice(&m.floats));
        true
    }

    /// The default morph weights of node `node`'s mesh in `model` (the node's own, else the
    /// mesh's, padded to the mesh's targets); None without a morphed mesh there.
    pub(crate) fn morph_defaults(&self, model: ModelId, node: usize) -> Option<Vec<f32>> {
        let m = self.gpu_model(model)?;
        let n = m.data.nodes.get(node)?;
        let mesh = m.data.meshes.get(n.mesh?)?;
        let targets = mesh.morph_target_count();
        if targets == 0 {
            return None;
        }
        let defaults = if n.default_morph_weights.is_empty() { &mesh.default_morph_weights } else { &n.default_morph_weights };
        Some(defaults.iter().copied().chain(std::iter::repeat(0.0)).take(targets).collect())
    }

    /// Puts `texture` into slot `kind` of material `material` of a model (None: the model's own
    /// texture again) for every instance (C#: `Model.SetMaterialTexture`). A normal map or an
    /// occlusion texture put into an empty slot switches that shading on. False for an unknown
    /// model (or one still loading) or material.
    pub(crate) fn set_material_texture(&mut self, model: ModelId, material: usize, kind: crate::data::ModelTextureKind, texture: Option<Arc<GpuTexture>>) -> bool {
        use crate::data::ModelTextureKind as K;
        let Some(ModelEntry::Mesh(model, _)) = self.models.get_mut(model) else {
            return false;
        };
        let Some(m) = model.materials.get_mut(material) else {
            return false;
        };
        let at = match kind {
            K::BaseColor => 0,
            K::MetallicRoughness => 1,
            K::Normal => 2,
            K::Occlusion => 3,
            K::Emissive => 4,
        };
        let present = texture.is_some() || m.own_present[at];
        m.bound[at] = texture.unwrap_or_else(|| m.own[at].clone());
        match kind {
            K::Normal => m.normal_map = present,
            K::Occlusion => {
                m.floats[20] = if present { 1.0 } else { 0.0 };
                self.queue.write_buffer(&m.uniform, 0, bytemuck::cast_slice(&m.floats));
            }
            _ => {}
        }
        let b = &m.bound;
        m.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics models material"),
            layout: &self.builder.material_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: m.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&b[0].view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&b[1].view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&b[2].view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&b[3].view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&b[4].view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&m.sampler) },
            ],
        });
        true
    }

    pub(crate) fn instance_bounds(&self, id: InstanceId) -> Option<Aabb> {
        let slot = self.slots.get(id)?;
        let info = self.model_info(slot.model)?;
        Some(info.animated_bounds.transformed(&slot.transform))
    }

    pub(crate) fn node_transform(&self, id: InstanceId, node: usize) -> Option<Mat4> {
        let slot = self.slots.get(id)?;
        let model = self.gpu_model(self.pose_model(slot.model)?)?;
        let local = match &slot.last_pose {
            Some(pose) => *pose.get(node)?,
            None => *model.rest_world.get(node)?,
        };
        Some(slot.transform * local)
    }

    /// The animation player of an instance (made on first use); None for an unknown instance
    /// or one whose model is not ready.
    pub(crate) fn animation(&mut self, id: InstanceId) -> Option<AnimationPlayer<'_>> {
        let model_id = self.pose_model(self.slots.get(id)?.model)?;
        let ModelEntry::Mesh(model, _) = self.models.get(model_id)? else {
            return None;
        };
        let slot = self.slots.get_mut(id)?;
        let player = slot.player.get_or_insert_with(|| PlayerSlot {
            data: PlayerData::new(&model.data.animations),
            locals: model.data.nodes.iter().map(|n| n.default_transform).collect(),
            weights: default_weights(&model.data, &model.morph_offsets, model.morph_count),
            posed: false,
            version: 0,
            mirror: None,
        });
        let source = PoseSource { nodes: &model.data.nodes, animations: &model.data.animations, morph_offsets: &model.morph_offsets, morph_count: model.morph_count };
        let target = PoseTarget { locals: &mut player.locals, weights: &mut player.weights, posed: &mut player.posed, version: &mut player.version };
        Some(AnimationPlayer::new(&mut player.data, source, target))
    }

    // ----------------------------------------------------------------------------- ground

    pub(crate) fn use_ground(&mut self, ground: Option<GroundId>) {
        self.active_ground = ground.filter(|g| self.grounds.get(*g).is_some());
    }

    pub(crate) fn remove_ground(&mut self, ground: GroundId) -> bool {
        if self.active_ground == Some(ground) {
            self.active_ground = None;
        }
        self.grounds.remove(ground).is_some()
    }

    /// Makes a ground from settings whose textures the caller resolved: `textures` holds the
    /// primary and secondary base colour, normal and ARM textures (None: a plain fallback).
    pub(crate) fn create_ground(&mut self, settings: &GroundSettings, textures: [Option<Arc<GpuTexture>>; 6]) -> GroundId {
        let b = &self.builder;
        let fallback = [b.white_srgb.clone(), b.flat_normal.clone(), b.white.clone(), b.white_srgb.clone(), b.flat_normal.clone(), b.white.clone()];
        let t: Vec<Arc<GpuTexture>> = textures.into_iter().zip(fallback).map(|(given, fallback)| given.unwrap_or(fallback)).collect();
        let primary = &settings.primary;
        let secondary_tile = settings.secondary.as_ref().map_or(1.0, |m| m.tile_size);
        let secondary_tint = settings.secondary.as_ref().map_or(Vec3::ONE, |m| m.tint);
        let endless = settings.size <= 0.0;
        let values = [
            1.0 / primary.tile_size.max(0.01),
            1.0 / secondary_tile.max(0.01),
            1.0 / settings.patch_size.max(0.01),
            if settings.secondary.is_some() { 1.0 } else { 0.0 },
            primary.tint.x,
            primary.tint.y,
            primary.tint.z,
            1.0,
            secondary_tint.x,
            secondary_tint.y,
            secondary_tint.z,
            1.0,
            // placement: x 1 for an endless ground (the grid follows the eye); y the height.
            if endless { 1.0 } else { 0.0 },
            settings.height,
            0.0,
            0.0,
        ];
        let uniform = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics ground", bytemuck::cast_slice(&values), wgpu::BufferUsages::UNIFORM);
        let sampler = self.builder.sampler(&SamplerInfo::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics ground"),
            layout: &self.pipelines.ground_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&t[0].view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&t[1].view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&t[2].view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&t[3].view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&t[4].view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&t[5].view) },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        // A grid of 64 x 64 quads (fog and depth are per pixel; the grid keeps the triangles
        // small enough for precise interpolation far away). An endless ground's grid is the
        // square -1..1, which the shader scales and centres under the eye.
        let n = 64u32;
        let (center, size) = if endless { (glam::Vec2::ZERO, 2.0) } else { (settings.center, settings.size) };
        let mut positions: Vec<f32> = Vec::with_capacity(((n + 1) * (n + 1) * 3) as usize);
        for z in 0..=n {
            for x in 0..=n {
                let fx = center.x + (x as f32 / n as f32 - 0.5) * size;
                let fz = center.y + (z as f32 / n as f32 - 0.5) * size;
                positions.extend_from_slice(&[fx, settings.height, fz]);
            }
        }
        let mut indices: Vec<u32> = Vec::with_capacity((n * n * 6) as usize);
        for z in 0..n {
            for x in 0..n {
                let i = z * (n + 1) + x;
                // Counter-clockwise seen from above (+y).
                indices.extend_from_slice(&[i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
            }
        }
        let vertices = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics ground", bytemuck::cast_slice(&positions), wgpu::BufferUsages::VERTEX);
        let index_buffer = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics ground", bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX);
        self.grounds.insert(Ground { vertices, indices: index_buffer, index_count: indices.len() as u32, bind_group, _textures: t })
    }

    // ------------------------------------------------------------------------------ frame

    /// Advances every instance's player by the step since the last frame (without sampling)
    /// and collects the once-clips that finished.
    fn advance_players(&mut self, scene_time: f64) {
        let step = self.last_time.map_or(0.0, |last| (scene_time - last).max(0.0)) as f32;
        self.last_time = Some(scene_time);
        self.finished.clear();
        let ids: Vec<InstanceId> = self.slots.iter().filter(|(_, s)| s.player.is_some()).map(|(id, _)| id).collect();
        for id in ids {
            let Some(model_id) = self.slots.get(id).and_then(|s| self.pose_model(s.model)) else {
                continue;
            };
            let Some(ModelEntry::Mesh(model, _)) = self.models.get(model_id) else {
                continue;
            };
            let Some(player) = self.slots.get_mut(id).and_then(|s| s.player.as_mut()) else {
                continue;
            };
            let source = PoseSource { nodes: &model.data.nodes, animations: &model.data.animations, morph_offsets: &model.morph_offsets, morph_count: model.morph_count };
            let target = PoseTarget { locals: &mut player.locals, weights: &mut player.weights, posed: &mut player.posed, version: &mut player.version };
            let mut p = AnimationPlayer::new(&mut player.data, source, target);
            p.advance(step);
            for (state, clip) in p.finished_states().iter().zip(p.finished_clips()) {
                self.finished.push((id, *state, *clip));
            }
        }
    }

    /// The pose an instance is drawn with this frame, for model `drawn` (its own model or a
    /// level of its level-of-detail model): None for the rest pose.
    fn sample_pose(&mut self, id: InstanceId, drawn: ModelId) -> Option<Vec<Mat4>> {
        let pose_model = self.pose_model(self.slots.get(id)?.model)?;
        let slot = self.slots.get(id)?;
        let playing = slot.player.as_ref().is_some_and(|p| p.data.has_states());
        let overridden = !slot.overrides.is_empty();
        if !playing && !overridden {
            return None;
        }
        if drawn == pose_model {
            let ModelEntry::Mesh(model, _) = self.models.get(pose_model)? else {
                return None;
            };
            let slot = self.slots.get_mut(id)?;
            let mut locals: Vec<NodeTransform> = match slot.player.as_mut() {
                Some(player) if playing => {
                    let source = PoseSource { nodes: &model.data.nodes, animations: &model.data.animations, morph_offsets: &model.morph_offsets, morph_count: model.morph_count };
                    let target = PoseTarget { locals: &mut player.locals, weights: &mut player.weights, posed: &mut player.posed, version: &mut player.version };
                    AnimationPlayer::new(&mut player.data, source, target).evaluate();
                    player.locals.clone()
                }
                _ => model.data.nodes.iter().map(|n| n.default_transform).collect(),
            };
            for (node, local) in &slot.overrides {
                if let Some(target) = locals.get_mut(*node) {
                    *target = *local;
                }
            }
            let mut pose = Pose::rest(&model.data);
            pose.set_locals(&model.data, &locals);
            Some(pose.world)
        } else if !playing {
            None
        } else {
            let ModelEntry::Mesh(model, _) = self.models.get(drawn)? else {
                return None;
            };
            let player = self.slots.get_mut(id)?.player.as_mut()?;
            if player.mirror.as_ref().is_none_or(|m| m.0 != drawn) {
                player.mirror = Some((drawn, PlayerData::new(&model.data.animations), model.data.nodes.iter().map(|n| n.default_transform).collect(), vec![0.0; model.morph_count]));
            }
            let (_, scratch, locals, weights) = player.mirror.as_mut().expect("made above");
            let (mut posed, mut version) = (false, 0);
            let source = PoseSource { nodes: &model.data.nodes, animations: &model.data.animations, morph_offsets: &model.morph_offsets, morph_count: model.morph_count };
            let target = PoseTarget { locals, weights, posed: &mut posed, version: &mut version };
            AnimationPlayer::evaluate_mirror(&player.data, scratch, source, target);
            let mut pose = Pose::rest(&model.data);
            pose.set_locals(&model.data, locals);
            Some(pose.world)
        }
    }

    pub(crate) fn prepare(&mut self, scene_time: f64, eyes: &[EyeCamera; 2]) -> FrameStats {
        let started = Instant::now();
        self.advance_players(scene_time);
        let mut stats = FrameStats { instances: self.slots.len() as u32, ..FrameStats::default() };
        let frusta = [eyes[0].frustum(), eyes[1].frustum()];
        let center = (eyes[0].position + eyes[1].position) * 0.5;
        let quality = self.quality;

        // 0. The local lights that matter to this frame, chosen once for both eyes from the point
        //    between them (none: nothing is written and no pipeline shades lights).
        self.light_count = 0;
        let mut spots: Vec<(u32, Mat4)> = Vec::new();
        if !self.local_lights.is_empty() || !self.directional_lights.is_empty() {
            // The additional directional lights come first (they reach everything), each as a
            // point light so far away along its direction that its light is parallel and even
            // over the scene (DIRECTIONAL_DISTANCE: over 400 m its direction turns by at most a
            // quarter of a degree and its strength changes by under 1 %); the local lights fill
            // the places left.
            let directional = self.directional_lights.len().min(crate::lighting::MAX_LOCAL_LIGHTS);
            let chosen = crate::lighting::select_local_lights(&self.local_lights, center, &frusta, crate::lighting::MAX_LOCAL_LIGHTS - directional);
            let mut block = vec![0.0f32; (LIGHTS_BYTES / 4) as usize];
            block[0] = (directional + chosen.len()) as f32;
            for (k, light) in self.directional_lights.iter().take(directional).enumerate() {
                let at = 4 + k * 16;
                let towards = (-light.direction).normalize_or(Vec3::Y);
                let position = center + towards * DIRECTIONAL_DISTANCE;
                block[at..at + 4].copy_from_slice(&position.extend(0.0).to_array());
                block[at + 4..at + 8].copy_from_slice(&(light.color * (DIRECTIONAL_DISTANCE * DIRECTIONAL_DISTANCE)).extend(0.0).to_array());
                block[at + 13] = -1.0;
            }
            for (k, index) in chosen.iter().enumerate() {
                let k = k + directional;
                let light = &self.local_lights[*index];
                let at = 4 + k * 16;
                let range = light.range();
                block[at..at + 4].copy_from_slice(&light.position().extend(if range.is_finite() { 1.0 / range } else { 0.0 }).to_array());
                block[at + 4..at + 8].copy_from_slice(&light.radiance().extend(if light.as_spot().is_some() { 1.0 } else { 0.0 }).to_array());
                if let Some(spot) = light.as_spot() {
                    block[at + 8..at + 12].copy_from_slice(&spot.direction.normalize().extend(spot.clamped_outer_angle().cos()).to_array());
                    block[at + 12] = spot.clamped_inner_angle().cos();
                }
                // A shadow layer (4 to 7) for the first four shadow-casting spotlights when spot
                // shadows are on; below 0: none.
                block[at + 13] = -1.0;
                if let Some(spot) = light.as_spot()
                    && self.shadow_settings.spots
                    && spot.casts_shadows
                    && spots.len() < crate::lighting::MAX_SHADOWED_SPOTLIGHTS
                {
                    let layer = 4 + spots.len() as u32;
                    let (matrix, per_metre) = crate::render::shadows::spot_view(spot.position, spot.direction, spot.clamped_outer_angle(), spot.range, self.shadow_settings.size(), self.shadow_settings.normal_offset);
                    block[at + 13] = layer as f32;
                    block[at + 14] = per_metre;
                    spots.push((layer, matrix));
                }
            }
            self.queue.write_buffer(&self.lights_buffer, 0, bytemuck::cast_slice(&block));
            self.light_count = (directional + chosen.len()) as u32;
            if self.keep_shading_numbers {
                self.lights_numbers = block;
            }
        } else if self.keep_shading_numbers {
            self.lights_numbers.clear();
        }

        let shadows_active = self.shadow_settings.sun || !spots.is_empty();

        // The fixed pipelines of the HDR target, and the ground's variant, on first use.
        self.pipelines.fixed(&self.device, self.hdr);
        let tone_constant = if self.hdr { 6 } else { tone_code(self.tone) as u8 + 1 };
        self.ground_bits = usize::from(self.light_count > 0) | if shadows_active { 2 } else { 0 } | if self.image.on.is_some() { 4 } else { 0 } | usize::from(tone_constant) * 8;
        self.pipelines.ensure_ground(&self.device, self.hdr, self.ground_bits);
        if self.multiview {
            self.pipelines.ensure_ground_mv(&self.device, self.hdr, self.ground_bits);
        }

        // 1. Cull and pick the level(s) of detail: (drawn model, instance, distance, the record's
        //    flag bits: a fading level's dither code).
        let mut visible: Vec<(ModelId, InstanceId, f32, u32)> = Vec::with_capacity(self.slots.len());
        let ids: Vec<InstanceId> = self.slots.iter().map(|(id, _)| id).collect();
        for id in ids {
            use crate::settings::LodState;
            let (model_id, transform, lod_level, shown, never_cull, followed) = {
                let s = self.slots.get(id).expect("listed above");
                (s.model, s.transform, s.lod_level, s.visible, s.never_cull, s.lod_followed)
            };
            if !shown {
                self.slots.get_mut(id).expect("live").lod_state = LodState::NotDrawn;
                continue;
            }
            // (bounds of the whole, the state, the drawn levels' models: the main one first)
            let (bounds, state, models): (Aabb, LodState, [Option<ModelId>; 2]) = match self.models.get(model_id) {
                Some(ModelEntry::Mesh(_, info)) => (info.animated_bounds, LodState::Whole(0), [Some(model_id), None]),
                Some(ModelEntry::Lod { levels, hysteresis, fade_band, info }) => {
                    let world = info.animated_bounds.transformed(&transform);
                    let distance = world.center().distance(center);
                    let state = if *fade_band > 0.0 {
                        let first = levels[0].max_distance;
                        let slack = if first.is_finite() && first > 0.0 { *hysteresis / first } else { 0.0 };
                        let followed = follow_distance(followed, distance, slack);
                        self.slots.get_mut(id).expect("live").lod_followed = Some(followed);
                        let maxima: Vec<f32> = levels.iter().map(|l| l.max_distance).collect();
                        choose_faded(&maxima, *fade_band, quality.lod_distance_scale, followed)
                    } else {
                        let boundaries: Vec<f32> = levels.iter().map(|l| l.max_distance * quality.lod_distance_scale).collect();
                        let level = choose_level(lod_level, distance, &boundaries, *hysteresis);
                        if level >= levels.len() {
                            self.slots.get_mut(id).expect("live").lod_level = levels.len() - 1;
                            LodState::BeyondCutOff
                        } else {
                            LodState::Whole(level)
                        }
                    };
                    let models = match state {
                        LodState::Whole(l) => [Some(levels[l].model), None],
                        LodState::Fading { level, next, .. } => [Some(levels[level].model), next.map(|n| levels[n].model)],
                        _ => [None, None],
                    };
                    (info.animated_bounds, state, models)
                }
                _ => {
                    self.slots.get_mut(id).expect("live").lod_state = LodState::NotDrawn;
                    continue;
                }
            };
            let Some(main) = models[0] else {
                stats.instances_too_far += 1;
                self.slots.get_mut(id).expect("live").lod_state = state;
                continue;
            };
            if !matches!(self.models.get(main), Some(ModelEntry::Mesh(..))) {
                self.slots.get_mut(id).expect("live").lod_state = LodState::NotDrawn;
                continue;
            }
            let level = match state {
                LodState::Whole(l) | LodState::Fading { level: l, .. } => l,
                _ => 0,
            };
            self.slots.get_mut(id).expect("live").lod_level = level;
            let world = bounds.transformed(&transform);
            let distance = world.distance_to(center);
            let limit = self.draw_distances.get(&model_id).map_or(quality.draw_distance, |d| d.min(quality.draw_distance));
            if distance > limit {
                stats.instances_too_far += 1;
                self.slots.get_mut(id).expect("live").lod_state = LodState::BeyondCutOff;
                continue;
            }
            if quality.frustum_culling && !never_cull && !frusta[0].intersects_box(&world) && !frusta[1].intersects_box(&world) {
                stats.instances_culled += 1;
                self.slots.get_mut(id).expect("live").lod_state = LodState::Culled;
                continue;
            }
            self.slots.get_mut(id).expect("live").lod_state = state;
            if main != model_id {
                if level == 0 {
                    stats.lod_near += 1;
                } else {
                    stats.lod_far += 1;
                }
            } else if matches!(self.models.get(model_id), Some(ModelEntry::Lod { .. })) {
                stats.lod_near += 1;
            }
            let from_eyes = world.center().distance(center);
            match state {
                LodState::Fading { progress, .. } => {
                    let step = (progress * DITHER_STEPS as f32).round() as u32;
                    visible.push((main, id, from_eyes, dither_bits(false, step)));
                    if let Some(next) = models[1]
                        && matches!(self.models.get(next), Some(ModelEntry::Mesh(..)))
                    {
                        visible.push((next, id, from_eyes, dither_bits(true, step)));
                    }
                }
                _ => visible.push((main, id, from_eyes, 0)),
            }
        }
        // Group by model, nearest first within a model (front to back helps early depth).
        visible.sort_by(|a, b| distance_band(a.2).cmp(&distance_band(b.2)).then(a.0.cmp(&b.0)).then(a.2.total_cmp(&b.2)));
        stats.instances_drawn = visible.iter().filter(|v| v.3 & INCOMING_BITS == 0).count() as u32;

        // 2. Poses (sampled only for the instances drawn within the animation distance).
        // Keyed by (instance, drawn model): a fading level-of-detail instance draws two levels.
        let mut poses: HashMap<(InstanceId, ModelId), Vec<Mat4>> = HashMap::new();
        for &(model_id, id, distance, bits) in &visible {
            // The nearer (or only) level's pose is the one read back (node matrices, bounds).
            let main = bits & INCOMING_BITS == 0;
            let Some(model) = self.gpu_model(model_id) else {
                continue;
            };
            let has_skins = !model.data.skins.is_empty();
            let overridden = self.slots.get(id).is_some_and(|s| !s.overrides.is_empty());
            if (model.data.animations.is_empty() && !overridden) || (has_skins && distance > quality.animation_distance) {
                if main && let Some(slot) = self.slots.get_mut(id) {
                    slot.last_pose = None;
                }
                continue;
            }
            match self.sample_pose(id, model_id) {
                Some(world) => {
                    if main {
                        stats.instances_animated += 1;
                        if let Some(slot) = self.slots.get_mut(id) {
                            slot.last_pose = Some(world.clone());
                        }
                    }
                    poses.insert((id, model_id), world);
                }
                None => {
                    if main && let Some(slot) = self.slots.get_mut(id) {
                        slot.last_pose = None;
                    }
                }
            }
        }

        // 3. Instance records, joint matrices and draws.
        self.records.clear();
        self.joint_data.clear();
        self.morph_records.clear();
        self.morph_data.clear();
        self.draws.clear();
        self.blended.clear();
        let mut joint_scratch: Vec<Mat4> = Vec::new();
        // (model, skin) -> joint base of the shared rest palette this frame.
        let mut rest_palettes: HashMap<(ModelId, usize), u32> = HashMap::new();
        let mut start = 0;
        while start < visible.len() {
            let model_id = visible[start].0;
            let band = distance_band(visible[start].2);
            let mut end = start;
            while end < visible.len() && visible[end].0 == model_id && distance_band(visible[end].2) == band {
                end += 1;
            }
            let group = &visible[start..end];
            start = end;
            let Some(ModelEntry::Mesh(model, _)) = self.models.get(model_id) else {
                continue;
            };
            // Per instance of the group: the joint base per skin.
            let mut joint_bases: Vec<Vec<u32>> = Vec::with_capacity(group.len());
            for &(_, id, _, _) in group {
                let mut bases = Vec::with_capacity(model.data.skins.len());
                match poses.get(&(id, model_id)) {
                    Some(world) => {
                        let mut pose = Pose::rest(&model.data);
                        pose.world.clone_from(world);
                        for skin in 0..model.data.skins.len() {
                            pose.joint_matrices(&model.data, skin, &mut joint_scratch);
                            bases.push((self.joint_data.len() / 12) as u32);
                            for m in &joint_scratch {
                                push_rows(&mut self.joint_data, m);
                            }
                        }
                    }
                    None => {
                        for (skin, rest_joints) in model.rest_joints.iter().enumerate() {
                            let base = *rest_palettes.entry((model_id, skin)).or_insert_with(|| {
                                let base = (self.joint_data.len() / 12) as u32;
                                self.joint_data.extend_from_slice(rest_joints);
                                base
                            });
                            bases.push(base);
                        }
                    }
                }
                joint_bases.push(bases);
            }
            let has_uv1 = model.uv1_buffer.is_some();
            let most_targets = model.morph.as_ref().map_or(0, |m| m.1);
            for mesh_node in &model.mesh_nodes {
                let first_record = (self.records.len() / 16) as u32;
                // Per instance of the group: its record's world matrix mirrors.
                let mut mirrored: Vec<bool> = Vec::with_capacity(group.len());
                let mesh_targets = model.data.meshes.get(mesh_node.mesh).map_or(0, |m| m.morph_target_count());
                for (i, &(_, id, _, bits)) in group.iter().enumerate() {
                    let slot = self.slots.get(id).expect("live");
                    // The record's morph weights: the application's override of the node (when
                    // this model is the one it poses), else the player's, else the node's or the
                    // mesh's defaults; padded to the model's most targets.
                    if most_targets > 0 {
                        let base = self.morph_data.len() as u32;
                        if mesh_targets > 0 {
                            let posed_here = model_id == self.pose_model(slot.model).unwrap_or(model_id);
                            let overridden = posed_here.then(|| slot.morph_overrides.iter().find(|(n, _)| *n == mesh_node.node).map(|(_, w)| w.as_slice())).flatten();
                            let from_player = posed_here
                                .then_some(slot.player.as_ref())
                                .flatten()
                                .and_then(|p| model.morph_offsets.get(mesh_node.node).copied().flatten().map(|o| &p.weights[o..o + mesh_targets]));
                            let node = &model.data.nodes[mesh_node.node];
                            let defaults = if node.default_morph_weights.is_empty() { &model.data.meshes[mesh_node.mesh].default_morph_weights } else { &node.default_morph_weights };
                            let weights = overridden.or(from_player).unwrap_or(defaults);
                            self.morph_data.extend(weights.iter().copied().chain(std::iter::repeat(0.0)).take(most_targets as usize));
                        } else {
                            self.morph_data.extend(std::iter::repeat_n(0.0, most_targets as usize));
                        }
                        self.morph_records.extend_from_slice(&[base, most_targets]);
                    } else {
                        self.morph_records.extend_from_slice(&[0, 0]);
                    }
                    // A hidden node's record gets a zero matrix: every vertex lands on one point,
                    // so the triangles cover no pixel, while the instance stays in the shared
                    // instanced draw (its other parts are drawn as usual).
                    if !slot.hidden_nodes.is_empty() && model_id == self.pose_model(slot.model).unwrap_or(model_id) && node_hidden(&model.data.nodes, &slot.hidden_nodes, mesh_node.node) {
                        self.records.extend_from_slice(&[0.0; 16]);
                        mirrored.push(false);
                        continue;
                    }
                    let (matrix, joint_base) = match mesh_node.skin {
                        Some(skin) => (slot.transform, joint_bases[i][skin]),
                        None => {
                            let node = poses.get(&(id, model_id)).map_or(model.rest_world[mesh_node.node], |w| w[mesh_node.node]);
                            (slot.transform * node, 0)
                        }
                    };
                    mirrored.push(glam::Mat3::from_mat4(matrix).determinant() < 0.0);
                    push_rows(&mut self.records, &matrix);
                    let (tint, glow) = (slot.look.tint, slot.look.highlight);
                    let unorm = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
                    let tint_bits = unorm(tint.x) | (unorm(tint.y) << 8) | (unorm(tint.z) << 16) | (unorm(tint.w) << 24);
                    // The last word: the joint base (21 bits), the flags above it.
                    let word = (joint_base & JOINT_BASE_MASK) | bits | if slot.receives_shadows { 0 } else { NO_SHADOW_RECEIVING };
                    self.records.extend_from_slice(&[pack_f16x2(glow.x, glow.y), pack_f16x2(glow.z, slot.emissive_strength.max(0.0)), f32::from_bits(tint_bits), f32::from_bits(word)]);
                }
                // A single instance of a model (a temple): each of its parts is culled on its own.
                let single = (group.len() == 1 && mesh_node.skin.is_none()).then(|| {
                    let slot = self.slots.get(group[0].1).expect("live");
                    let node = poses.get(&(group[0].1, model_id)).map_or(model.rest_world[mesh_node.node], |w| w[mesh_node.node]);
                    slot.transform * node
                });
                for primitive in &mesh_node.primitives {
                    if let Some(world) = single
                        && quality.frustum_culling
                    {
                        let bounds = primitive.bounds.transformed(&world);
                        if !frusta[0].intersects_box(&bounds) && !frusta[1].intersects_box(&bounds) {
                            continue;
                        }
                    }
                    let material = &model.materials[primitive.material];
                    let base = PipelineKey { local_lights: self.light_count > 0, shadows: shadows_active, image_light: self.image.on.is_some(), hdr: self.hdr, tone: tone_constant, ..base_key(material, primitive, has_uv1, model.wide_joints) };
                    let key = |faces: u8, faded: bool, mirror: bool, dither: bool| PipelineKey { faces, faded, mirrored: mirror, dither, ..base };
                    let draw = |pipeline: usize, first_instance: u32, instance_count: u32| Draw {
                        band,
                        pipeline,
                        prepass: None,
                        pipeline_mv: NO_PIPELINE,
                        prepass_mv: NO_PIPELINE,
                        model: model_id,
                        material: primitive.material as u32,
                        first_index: primitive.first_index,
                        index_count: primitive.index_count,
                        base_vertex: primitive.base_vertex,
                        first_instance,
                        instance_count,
                    };
                    let blended_material = material.alpha == MaterialAlphaMode::Blend;
                    // Faded instances are drawn blended, one by one; the others go into one
                    // instanced draw, except mirrored ones (their winding is flipped: a pipeline
                    // of their own, one draw each).
                    let faded: Vec<usize> = group.iter().enumerate().filter(|(_, (_, s, _, _))| self.slots.get(*s).is_some_and(|s| s.look.tint.w < 0.999)).map(|(i, _)| i).collect();
                    // Levels in a level-of-detail fade: one by one with the dither variant.
                    let dithered = |i: usize| group[i].3 & DITHER_BITS != 0;
                    let any_dithered = (0..group.len()).any(dithered);
                    if !blended_material {
                        let pipelines_for = |pipelines: &mut Pipelines, device: &wgpu::Device, mirror: bool, dither: bool| {
                            if quality.depth_prepass {
                                (pipelines.get(device, PipelineKey { stage: 2, ..key(0, false, mirror, dither) }), Some(pipelines.get(device, PipelineKey { stage: 1, ..key(0, false, mirror, dither) })))
                            } else {
                                (pipelines.get(device, key(0, false, mirror, dither)), None)
                            }
                        };
                        let (pipeline, prepass) = pipelines_for(&mut self.pipelines, &self.device, false, false);
                        let with = |d: Draw, prepass: Option<usize>| Draw { prepass, ..d };
                        if faded.is_empty() && !mirrored.contains(&true) && !any_dithered {
                            self.draws.push(with(draw(pipeline, first_record, group.len() as u32), prepass));
                        } else {
                            for i in 0..group.len() {
                                if faded.contains(&i) {
                                    continue;
                                }
                                if mirrored[i] || dithered(i) {
                                    let (pipeline, prepass) = pipelines_for(&mut self.pipelines, &self.device, mirrored[i], dithered(i));
                                    self.draws.push(with(draw(pipeline, first_record + i as u32, 1), prepass));
                                } else {
                                    self.draws.push(with(draw(pipeline, first_record + i as u32, 1), prepass));
                                }
                            }
                        }
                    }
                    for (i, &(_, id, _, _)) in group.iter().enumerate() {
                        if !blended_material && !faded.contains(&i) {
                            continue;
                        }
                        let slot = self.slots.get(id).expect("live");
                        // The sort key: where the current pose puts the part, or its rest pose.
                        let posed = if self.quality.sort_blended_by_current_pose { poses.get(&(id, model_id)) } else { None };
                        let node = posed.map_or(model.rest_world[mesh_node.node], |w| w[mesh_node.node]);
                        let world_center = (slot.transform * node).transform_point3(primitive.center);
                        let depth = world_center.distance(center);
                        let faces: &[u8] = if blended_material && material.double_sided && self.quality.two_pass_double_sided { &[1, 2] } else { &[0] };
                        for &face in faces {
                            let pipeline = self.pipelines.get(&self.device, key(face, !blended_material, mirrored[i], dithered(i)));
                            let mut d = draw(pipeline, first_record + i as u32, 1);
                            // The sort key rides in `instance_count`'s place until sorted.
                            d.instance_count = depth.to_bits();
                            self.blended.push(d);
                        }
                    }
                }
            }
        }
        // Blended parts far to near (stable: back faces before front faces of one part).
        self.blended.sort_by(|a, b| f32::from_bits(b.instance_count).total_cmp(&f32::from_bits(a.instance_count)));
        for d in &mut self.blended {
            d.instance_count = 1;
        }
        // Multiview: each draw's one-pass twin (the same key drawing both views).
        if self.multiview {
            let (pipelines, device) = (&mut self.pipelines, &self.device);
            let mut twin = |index: usize| {
                let key = pipelines.keys[index];
                pipelines.get(device, PipelineKey { multiview: true, ..key })
            };
            for d in self.draws.iter_mut().chain(self.blended.iter_mut()) {
                d.pipeline_mv = twin(d.pipeline);
                d.prepass_mv = d.prepass.map_or(NO_PIPELINE, &mut twin);
            }
        }
        // Opaque draws: near bands first (early depth rejects what nearer things hide - the
        // foliage overdraw), then by pipeline, model and material within a band.
        self.draws.sort_by_key(|d| (d.band, d.pipeline, d.model, d.material));

        // 3b. The shadow passes (their casters' records follow the eyes' records).
        let shadow_block = if shadows_active { self.prepare_shadows(eyes, center, &poses, &spots) } else { None };
        if self.keep_shading_numbers {
            self.shadow_numbers = shadow_block.map(|b| b.to_vec());
        }
        if shadow_block.is_none() {
            self.shadow.passes.clear();
            self.shadow.views.clear();
            self.shadow.recorded = true;
        }

        // 4. Uploads.
        let record_bytes = (self.records.len() * 4) as u64;
        if record_bytes > self.instance_buffer.size() {
            self.instance_buffer = buffer(&self.device, "codebrix-hmd-graphics models instances", record_bytes.next_power_of_two(), wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST);
        }
        if record_bytes > 0 {
            self.queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&self.records));
        }
        let joint_bytes = (self.joint_data.len() * 4) as u64;
        let weight_bytes = (self.morph_data.len() * 4) as u64;
        let mut regroup = false;
        if joint_bytes > self.joint_buffer.size() {
            self.joint_buffer = buffer(&self.device, "codebrix-hmd-graphics models joints", joint_bytes.next_power_of_two(), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            regroup = true;
        }
        if weight_bytes > self.morph_weight_buffer.size() {
            self.morph_weight_buffer = buffer(&self.device, "codebrix-hmd-graphics models morph weights", weight_bytes.next_power_of_two(), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST);
            regroup = true;
        }
        if regroup {
            self.rebuild_frame_groups();
        }
        if joint_bytes > 0 {
            self.queue.write_buffer(&self.joint_buffer, 0, bytemuck::cast_slice(&self.joint_data));
        }
        // The morph streams exist only when a drawn model has morph targets (otherwise every
        // record's entry is (0, 0) and no morphed pipeline reads them).
        if weight_bytes > 0 {
            self.queue.write_buffer(&self.morph_weight_buffer, 0, bytemuck::cast_slice(&self.morph_data));
            let record_bytes = (self.morph_records.len() * 4) as u64;
            if record_bytes > self.morph_record_buffer.size() {
                self.morph_record_buffer = buffer(&self.device, "codebrix-hmd-graphics models morph records", record_bytes.next_power_of_two(), wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST);
            }
            self.queue.write_buffer(&self.morph_record_buffer, 0, bytemuck::cast_slice(&self.morph_records));
        }
        let mut pair = Vec::with_capacity(144);
        for (eye, camera) in eyes.iter().enumerate() {
            let floats = self.frame_uniforms(camera, scene_time);
            self.queue.write_buffer(&self.frame_buffers[eye], 0, bytemuck::cast_slice(&floats));
            pair.extend_from_slice(&floats);
        }
        if self.multiview {
            if self.frame_pair.is_none() {
                let buffer = buffer(&self.device, "codebrix-hmd-graphics models frame pair", 2 * FRAME_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
                let group = self.pair_group(&buffer);
                self.frame_pair = Some((buffer, group));
            }
            self.pipelines.fixed_mv(&self.device, self.hdr);
            if let Some((buffer, _)) = &self.frame_pair {
                self.queue.write_buffer(buffer, 0, bytemuck::cast_slice(&pair));
            }
        }
        // The shadow block (zeros while there are no shadows: no cascade, nothing sampled) and
        // each shadow view's frame block (the left eye's, with the light's view-projection).
        match &shadow_block {
            Some(block) => {
                self.queue.write_buffer(&self.shadow.block, 0, bytemuck::cast_slice(block));
                let base = self.frame_uniforms(&eyes[0], scene_time);
                for (layer, _) in &self.shadow.passes {
                    let matrix = Mat4::from_cols_slice(&block[16 + *layer as usize * 16..32 + *layer as usize * 16]);
                    let mut floats = base;
                    floats[0..16].copy_from_slice(&matrix.to_cols_array());
                    floats[16..32].copy_from_slice(&matrix.inverse().to_cols_array());
                    self.queue.write_buffer(&self.shadow.view_buffers[*layer as usize], 0, bytemuck::cast_slice(&floats));
                }
            }
            None if self.shadow.maps.is_some() => self.queue.write_buffer(&self.shadow.block, 0, &[0u8; 16]),
            None => {}
        }
        stats.upload_bytes = record_bytes + joint_bytes;
        let mut calls = (self.draws.len() + self.blended.len()) as u32 + u32::from(self.sky.mode == SkyMode::Gradient);
        let mut triangles: u64 = self.draws.iter().chain(&self.blended).map(|d| u64::from(d.index_count / 3) * u64::from(d.instance_count)).sum();
        // The depth pre-pass draws its parts a second time.
        let prepassed = self.draws.iter().filter(|d| d.prepass.is_some());
        calls += prepassed.clone().count() as u32;
        triangles += prepassed.map(|d| u64::from(d.index_count / 3) * u64::from(d.instance_count)).sum::<u64>();
        if let Some(ground) = self.active() {
            calls += 1;
            triangles += u64::from(ground.index_count / 3);
        }
        stats.draw_calls_per_eye = calls;
        stats.triangles_per_eye = triangles;
        stats.cpu_prepare_ms = started.elapsed().as_secs_f64() * 1000.0;
        stats.cpu_record_ms = self.stats.cpu_record_ms;
        self.stats = stats;
        stats
    }

    fn active(&self) -> Option<&Ground> {
        self.active_ground.and_then(|g| self.grounds.get(g))
    }

    /// The frame uniform block of one eye (layout: `Frame` in model.wgsl and ground.wgsl).
    fn frame_uniforms(&self, camera: &EyeCamera, scene_time: f64) -> [f32; 72] {
        let l = &self.lighting;
        let fog = &self.fog;
        let view_proj = camera.view_projection();
        let mut u = [0.0f32; 72];
        u[0..16].copy_from_slice(&view_proj.to_cols_array());
        u[16..32].copy_from_slice(&view_proj.inverse().to_cols_array());
        u[32..36].copy_from_slice(&camera.position.extend(l.exposure).to_array());
        let towards_sun = (-l.sun_direction).normalize_or(Vec3::Y);
        u[36..40].copy_from_slice(&towards_sun.extend(if self.quality.specular { 1.0 } else { 0.0 }).to_array());
        u[40..44].copy_from_slice(&l.sun_color.extend(if self.quality.normal_maps { 1.0 } else { 0.0 }).to_array());
        // The ambient's up direction rides folded in the two colours' spare places.
        let up = l.up_folded();
        u[44..48].copy_from_slice(&l.sky_ambient.extend(up[0]).to_array());
        u[48..52].copy_from_slice(&l.ground_ambient.extend(up[1]).to_array());
        u[52..56].copy_from_slice(&fog.color.extend(fog.max_amount.clamp(0.0, 1.0)).to_array());
        let span = (fog.end - fog.start).max(0.001);
        // The scene time is wrapped at an hour so that f32 keeps millisecond precision.
        u[56..60].copy_from_slice(&[fog.start, 1.0 / span, (scene_time % 3600.0) as f32, ENDLESS_GROUND_HALF_SIZE]);
        u[60..64].copy_from_slice(&self.sky.zenith.extend(if self.sky.sun_disc { 1.0 } else { 0.0 }).to_array());
        let horizon = self.sky.horizon.unwrap_or(fog.color);
        // The tone operator's number (tone.wgsl); the HDR path writes linear colour (5) and its
        // post pass applies the operator.
        let operator = if self.hdr { 5.0 } else { tone_code(self.tone) };
        u[64..68].copy_from_slice(&horizon.extend(operator).to_array());
        if let Some((intensity, rotation, last_mip)) = self.image.on {
            u[68..72].copy_from_slice(&[1.0, intensity, last_mip, rotation]);
        }
        u
    }

    /// Makes the frame bind groups again (after a buffer grew or the shadow maps were made): the
    /// eyes' with the shadow maps (or the 1 x 1 stand-in), the shadow views' with the stand-in.
    /// The multiview frame group of a pair buffer (the same bindings as the eyes' groups).
    fn pair_group(&self, pair: &wgpu::Buffer) -> wgpu::BindGroup {
        let maps = self.shadow.maps.as_ref().map_or(&self.shadow.dummy, |m| &m.2);
        frame_group(&self.device, &self.pipelines.frame_layout, FrameBuffers { frame: pair, joints: &self.joint_buffer, weights: &self.morph_weight_buffer, lights: &self.lights_buffer, shadow_block: &self.shadow.block, shadow_maps: maps, shadow_sampler: &self.shadow.sampler, image: &self.image })
    }

    pub(crate) fn rebuild_frame_groups(&mut self) {
        self.shadow.epoch += 1;
        let maps = self.shadow.maps.as_ref().map_or(&self.shadow.dummy, |m| &m.2);
        let b = |frame| FrameBuffers { frame, joints: &self.joint_buffer, weights: &self.morph_weight_buffer, lights: &self.lights_buffer, shadow_block: &self.shadow.block, shadow_maps: maps, shadow_sampler: &self.shadow.sampler, image: &self.image };
        self.frame_groups = [0, 1].map(|i| frame_group(&self.device, &self.pipelines.frame_layout, b(&self.frame_buffers[i])));
        if let Some((buffer, _)) = &self.frame_pair {
            let group = frame_group(&self.device, &self.pipelines.frame_layout, b(buffer));
            self.frame_pair.as_mut().expect("checked above").1 = group;
        }
        let dummy = |frame| FrameBuffers { frame, joints: &self.joint_buffer, weights: &self.morph_weight_buffer, lights: &self.lights_buffer, shadow_block: &self.shadow.block, shadow_maps: &self.shadow.dummy, shadow_sampler: &self.shadow.sampler, image: &self.image };
        self.shadow.view_groups = self.shadow.view_buffers.iter().map(|f| frame_group(&self.device, &self.pipelines.frame_layout, dummy(f))).collect();
    }

    /// Records this frame's shadow passes into `encoder` (once a frame; later calls do nothing).
    /// `timestamps` (its beginning-of-pass index only) is written at the start of the first
    /// pass. False when there was nothing to record.
    /// What the lit meshes share with the models: the local lights and the shadow maps (frame
    /// group bindings 3 to 6), and this frame's shadow views.
    pub(crate) fn shared_shading(&self) -> SharedShading<'_> {
        SharedShading {
            lights: &self.lights_buffer,
            light_count: self.light_count,
            shadow_block: &self.shadow.block,
            shadow_maps: self.shadow.maps.as_ref().map_or(&self.shadow.dummy, |m| &m.2),
            dummy_maps: &self.shadow.dummy,
            shadow_sampler: &self.shadow.sampler,
            epoch: self.shadow.epoch,
            views: &self.shadow.views,
            hdr: self.hdr,
        }
    }

    /// Records this frame's shadow passes; `extra` draws more casters into each pass (the lit
    /// meshes), given the pass and its layer.
    pub(crate) fn render_shadows(&mut self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>, mut extra: impl FnMut(&mut wgpu::RenderPass<'_>, u32)) -> bool {
        if self.shadow.recorded || self.shadow.passes.is_empty() {
            self.shadow.recorded = true;
            return false;
        }
        self.shadow.recorded = true;
        let passes = std::mem::take(&mut self.shadow.passes);
        let mut timestamps = timestamps.map(|t| wgpu::RenderPassTimestampWrites { end_of_pass_write_index: None, ..t });
        for (layer, draws) in &passes {
            let Some((_, _, _, layer_views)) = &self.shadow.maps else {
                break;
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("codebrix-hmd-graphics shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &layer_views[*layer as usize], depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: timestamps.take(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.shadow.view_groups[*layer as usize], &[]);
            let mut state = DrawState::default();
            for d in draws {
                self.record(&mut pass, d, &mut state);
            }
            extra(&mut pass, *layer);
        }
        self.shadow.passes = passes;
        true
    }

    /// Builds this frame's shadow passes (render/shadows.rs): the sun's cascades for both eyes and
    /// the shadowed spotlights' views (`spots`: (layer, view-projection)); their casters culled
    /// per view; records appended to the frame's records. Returns the shadow block's values.
    fn prepare_shadows(&mut self, eyes: &[EyeCamera; 2], center: Vec3, poses: &HashMap<(InstanceId, ModelId), Vec<Mat4>>, spots: &[(u32, Mat4)]) -> Option<[f32; (SHADOW_BLOCK_BYTES / 4) as usize]> {
        let settings = self.shadow_settings;
        let cascades = if settings.sun { crate::render::shadows::sun_cascades(eyes, self.lighting.sun_direction, &settings) } else { Vec::new() };
        if cascades.is_empty() && spots.is_empty() {
            return None;
        }
        let size = settings.size();
        if self.shadow.maps.as_ref().is_none_or(|m| m.0 != size) {
            let (texture, array, layers) = depth_array(&self.device, size, 8);
            self.shadow.maps = Some((size, texture, array, layers));
            if self.shadow.view_buffers.is_empty() {
                self.shadow.view_buffers = (0..8).map(|_| buffer(&self.device, "codebrix-hmd-graphics shadow view", FRAME_BYTES, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST)).collect();
            }
            self.rebuild_frame_groups();
        }
        let mut block = [0.0f32; (SHADOW_BLOCK_BYTES / 4) as usize];
        block[0] = cascades.len() as f32;
        block[1] = settings.softness.clamp(1, 3) as f32;
        block[2] = settings.normal_offset.max(0.0);
        block[3] = 1.0 / size as f32;
        for (c, cascade) in cascades.iter().enumerate() {
            block[4 + c] = cascade.far;
            block[12 + c] = cascade.texel_world;
        }
        block[8..12].copy_from_slice(&center.extend(1.0).to_array());
        // After the matrices: strengths, the blend band and the region (shading.wgsl `Shadows`).
        let region = if settings.sun { settings.region() } else { None };
        block[144..148].copy_from_slice(&[settings.sun_strength.clamp(0.0, 1.0), settings.spot_strength.clamp(0.0, 1.0), if settings.cascade_blend.is_finite() { settings.cascade_blend.clamp(0.0, 0.5) } else { 0.0 }, f32::from(region.is_some())]);
        if let Some((lo, hi)) = region {
            block[148..152].copy_from_slice(&lo.extend(0.0).to_array());
            block[152..156].copy_from_slice(&hi.extend(0.0).to_array());
        }
        let mut views: Vec<(u32, Mat4)> = cascades.iter().enumerate().map(|(c, k)| (c as u32, k.matrix)).collect();
        views.extend_from_slice(spots);
        for (layer, matrix) in &views {
            block[16 + *layer as usize * 16..32 + *layer as usize * 16].copy_from_slice(&matrix.to_cols_array());
        }
        // Casters per view: every visible instance of a ready model whose culling bounds reach
        // into the view's volume (not only those the eyes see).
        let mut passes = Vec::new();
        let mut rest_palettes: HashMap<(ModelId, usize), u32> = HashMap::new();
        let mut joint_scratch = Vec::new();
        for (layer, matrix) in &views {
            let volume = crate::render::shadows::view_volume(matrix);
            let mut casters: Vec<(ModelId, InstanceId)> = Vec::new();
            for (id, slot) in self.slots.iter() {
                if !slot.visible || !slot.casts_shadows {
                    continue;
                }
                let drawn = match self.models.get(slot.model) {
                    Some(ModelEntry::Mesh(..)) => slot.model,
                    Some(ModelEntry::Lod { levels, .. }) => levels[slot.lod_level.min(levels.len() - 1)].model,
                    _ => continue,
                };
                let Some(ModelEntry::Mesh(_, info)) = self.models.get(drawn) else {
                    continue;
                };
                if volume.intersects_box(&info.animated_bounds.transformed(&slot.transform)) {
                    casters.push((drawn, id));
                }
            }
            casters.sort_by_key(|c| c.0);
            let mut draws = Vec::new();
            let mut start = 0;
            while start < casters.len() {
                let model_id = casters[start].0;
                let mut end = start;
                while end < casters.len() && casters[end].0 == model_id {
                    end += 1;
                }
                let group = &casters[start..end];
                start = end;
                let Some(ModelEntry::Mesh(model, _)) = self.models.get(model_id) else {
                    continue;
                };
                // Joint palettes: the pose drawn this frame, else the rest palette.
                let mut joint_bases: Vec<Vec<u32>> = Vec::with_capacity(group.len());
                for &(_, id) in group {
                    let mut bases = Vec::new();
                    match poses.get(&(id, model_id)) {
                        Some(world) => {
                            let mut pose = Pose::rest(&model.data);
                            pose.world.clone_from(world);
                            for skin in 0..model.data.skins.len() {
                                pose.joint_matrices(&model.data, skin, &mut joint_scratch);
                                bases.push((self.joint_data.len() / 12) as u32);
                                for m in &joint_scratch {
                                    push_rows(&mut self.joint_data, m);
                                }
                            }
                        }
                        None => {
                            for (skin, rest_joints) in model.rest_joints.iter().enumerate() {
                                let base = *rest_palettes.entry((model_id, skin)).or_insert_with(|| {
                                    let base = (self.joint_data.len() / 12) as u32;
                                    self.joint_data.extend_from_slice(rest_joints);
                                    base
                                });
                                bases.push(base);
                            }
                        }
                    }
                    joint_bases.push(bases);
                }
                let has_uv1 = model.uv1_buffer.is_some();
                let most_targets = model.morph.as_ref().map_or(0, |m| m.1);
                for mesh_node in &model.mesh_nodes {
                    let first_record = (self.records.len() / 16) as u32;
                    let mesh_targets = model.data.meshes.get(mesh_node.mesh).map_or(0, |m| m.morph_target_count());
                    for (i, &(_, id)) in group.iter().enumerate() {
                        let slot = self.slots.get(id).expect("live");
                        if most_targets > 0 {
                            let base = self.morph_data.len() as u32;
                            let weights: Vec<f32> = match (&slot.player, model.morph_offsets.get(mesh_node.node).copied().flatten()) {
                                (Some(p), Some(o)) if mesh_targets > 0 && model_id == self.pose_model(slot.model).unwrap_or(model_id) => p.weights[o..o + mesh_targets].to_vec(),
                                _ => model.data.nodes[mesh_node.node].default_morph_weights.clone(),
                            };
                            self.morph_data.extend(weights.into_iter().chain(std::iter::repeat(0.0)).take(most_targets as usize));
                            self.morph_records.extend_from_slice(&[base, most_targets]);
                        } else {
                            self.morph_records.extend_from_slice(&[0, 0]);
                        }
                        if !slot.hidden_nodes.is_empty() && model_id == self.pose_model(slot.model).unwrap_or(model_id) && node_hidden(&model.data.nodes, &slot.hidden_nodes, mesh_node.node) {
                            self.records.extend_from_slice(&[0.0; 16]);
                            continue;
                        }
                        let (matrix, joint_base) = match mesh_node.skin {
                            Some(skin) => (slot.transform, joint_bases[i][skin]),
                            None => (slot.transform * poses.get(&(id, model_id)).map_or(model.rest_world[mesh_node.node], |w| w[mesh_node.node]), 0),
                        };
                        push_rows(&mut self.records, &matrix);
                        self.records.extend_from_slice(&[0.0, 0.0, f32::from_bits(u32::MAX), f32::from_bits(joint_base)]);
                    }
                    for primitive in &mesh_node.primitives {
                        let material = &model.materials[primitive.material];
                        if material.alpha == MaterialAlphaMode::Blend {
                            continue;
                        }
                        let key = PipelineKey { stage: 3, ..base_key(material, primitive, has_uv1, model.wide_joints) };
                        let pipeline = self.pipelines.get(&self.device, key);
                        draws.push(Draw { band: 0, pipeline, prepass: None, pipeline_mv: NO_PIPELINE, prepass_mv: NO_PIPELINE, model: model_id, material: primitive.material as u32, first_index: primitive.first_index, index_count: primitive.index_count, base_vertex: primitive.base_vertex, first_instance: first_record, instance_count: group.len() as u32 });
                    }
                }
            }
            passes.push((*layer, draws));
        }
        self.shadow.passes = passes;
        self.shadow.views = views;
        self.shadow.recorded = false;
        Some(block)
    }

    /// The hidden-area mask (first in each eye pass: written at the near plane, nothing else is
    /// shaded there).
    /// The fixed pipelines of the format the eye passes draw into (made in prepare).
    /// With `eye` [`BOTH_EYES`], the one-pass (multiview) pipelines.
    fn fixed(&self, eye: usize) -> &crate::render::gpu::FixedPipelines {
        let p = &self.pipelines;
        match (eye == BOTH_EYES, self.hdr) {
            (false, false) => &p.fixed,
            (false, true) => p.hdr_fixed.as_ref().unwrap_or(&p.fixed),
            (true, false) => p.mv_fixed.as_ref().expect("made in prepare for a multiview frame"),
            (true, true) => p.mv_hdr_fixed.as_ref().expect("made in prepare for a multiview frame"),
        }
    }

    /// The frame group of eye `eye` (or both, [`BOTH_EYES`]).
    fn frame_group_of(&self, eye: usize) -> &wgpu::BindGroup {
        match (&self.frame_pair, eye) {
            (Some((_, group)), BOTH_EYES) => group,
            _ => &self.frame_groups[eye.min(1)],
        }
    }

    /// The shadow maps' 2D-array view (the 1 x 1 stand-in while there are no maps), and the
    /// comparison sampler the shaders read them with.
    pub(crate) fn shadow_maps(&self) -> (&wgpu::TextureView, &wgpu::Sampler) {
        (self.shadow.maps.as_ref().map_or(&self.shadow.dummy, |m| &m.2), &self.shadow.sampler)
    }

    /// True when the last `prepare` made everything a one-pass (multiview) frame draws with.
    pub(crate) fn multiview_prepared(&self) -> bool {
        self.multiview && self.frame_pair.is_some()
    }

    pub(crate) fn draw_mask(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        let mask = if eye == BOTH_EYES { &self.mask_pair } else { &self.masks[eye.min(1)] };
        if let Some((buffer, count)) = mask {
            pass.set_pipeline(&self.fixed(eye).mask);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }

    /// The opaque and alpha-tested model parts of eye `eye` (with the depth pre-pass first when
    /// it is on).
    pub(crate) fn draw_opaque(&mut self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        let started = Instant::now();
        let multiview = eye == BOTH_EYES;
        pass.set_bind_group(0, self.frame_group_of(eye), &[]);
        if self.draws.iter().any(|d| d.prepass.is_some()) {
            let mut state = DrawState { multiview, ..DrawState::default() };
            for d in &self.draws {
                if let Some(prepass) = d.prepass {
                    self.record(pass, &Draw { pipeline: prepass, pipeline_mv: d.prepass_mv, ..*d }, &mut state);
                }
            }
        }
        let mut state = DrawState { multiview, ..DrawState::default() };
        for d in &self.draws {
            self.record(pass, d, &mut state);
        }
        self.stats.cpu_record_ms = started.elapsed().as_secs_f64() * 1000.0;
    }

    /// The ground and the sky of eye `eye` (after everything opaque: the sky is drawn only where
    /// nothing else is, at the far plane).
    pub(crate) fn draw_background(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        pass.set_bind_group(0, self.frame_group_of(eye), &[]);
        if let Some(ground) = self.active() {
            let fixed = self.fixed(eye);
            pass.set_pipeline(fixed.grounds[self.ground_bits].as_ref().or(fixed.grounds[0].as_ref()).expect("variant 0 always exists"));
            pass.set_bind_group(1, &ground.bind_group, &[]);
            pass.set_vertex_buffer(0, ground.vertices.slice(..));
            pass.set_index_buffer(ground.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..ground.index_count, 0, 0..1);
        }
        if let Some(skybox) = &self.skybox {
            pass.set_pipeline(&self.fixed(eye).skybox);
            pass.set_bind_group(1, &skybox.group, &[]);
            pass.draw(0..3, 0..1);
        } else if self.sky.mode == SkyMode::Gradient {
            pass.set_pipeline(&self.fixed(eye).sky);
            pass.draw(0..3, 0..1);
        }
    }

    /// The alpha-blended model parts of eye `eye`, far to near.
    pub(crate) fn draw_blended(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        pass.set_bind_group(0, self.frame_group_of(eye), &[]);
        let mut state = DrawState { multiview: eye == BOTH_EYES, ..DrawState::default() };
        for d in &self.blended {
            self.record(pass, d, &mut state);
        }
    }

    fn record(&self, pass: &mut wgpu::RenderPass<'_>, d: &Draw, state: &mut DrawState) {
        let Some(model) = self.gpu_model(d.model) else {
            return;
        };
        let index = if state.multiview { d.pipeline_mv } else { d.pipeline };
        if index == NO_PIPELINE {
            return;
        }
        let pipeline_changed = state.pipeline != Some(index);
        if pipeline_changed {
            pass.set_pipeline(&self.pipelines.list[index]);
            state.pipeline = Some(index);
        }
        if state.model != Some(d.model) || pipeline_changed {
            // The streams sit in the slots the pipeline's key gives them (gpu.rs,
            // PipelineKey::slots), so they are bound again when the pipeline changes.
            let key = self.pipelines.keys[index];
            let (skin_slot, uv1_slot, morph_slot) = key.slots();
            pass.set_vertex_buffer(0, model.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            if let (Some(slot), Some(skin)) = (skin_slot, &model.skin_buffer) {
                pass.set_vertex_buffer(slot, skin.slice(..));
            }
            if let (Some(slot), Some(uv1)) = (uv1_slot, &model.uv1_buffer) {
                pass.set_vertex_buffer(slot, uv1.slice(..));
            }
            if let (Some(slot), Some((group, _))) = (morph_slot, &model.morph) {
                pass.set_vertex_buffer(slot, self.morph_record_buffer.slice(..));
                pass.set_bind_group(2, group, &[]);
            }
            if state.model != Some(d.model) {
                pass.set_index_buffer(model.index_buffer.slice(..), model.index_format);
                state.model = Some(d.model);
                state.material = None;
            }
        }
        if state.material != Some(d.material) {
            pass.set_bind_group(1, &model.materials[d.material as usize].bind_group, &[]);
            state.material = Some(d.material);
        }
        pass.draw_indexed(d.first_index..d.first_index + d.index_count, d.base_vertex, d.first_instance..d.first_instance + d.instance_count);
    }

    pub(crate) fn set_eye_mask(&mut self, eye: usize, triangles: &[glam::Vec2]) {
        let Some(slot) = self.masks.get_mut(eye) else {
            return;
        };
        let count = triangles.len() / 3 * 3;
        *slot = (count > 0).then(|| {
            let floats: Vec<f32> = triangles[..count].iter().flat_map(|p| [p.x, p.y]).collect();
            (buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics mask", bytemuck::cast_slice(&floats), wgpu::BufferUsages::VERTEX), count as u32)
        });
        self.masks_changed(eye, triangles);
    }

    /// Keeps the one-pass mask (both eyes' triangles, each vertex with its eye in z) in step.
    fn masks_changed(&mut self, eye: usize, triangles: &[glam::Vec2]) {
        self.mask_triangles[eye.min(1)] = triangles[..triangles.len() / 3 * 3].to_vec();
        let floats: Vec<f32> = self.mask_triangles.iter().enumerate().flat_map(|(e, t)| t.iter().flat_map(move |p| [p.x, p.y, e as f32])).collect();
        self.mask_pair = (!floats.is_empty()).then(|| (buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics mask pair", bytemuck::cast_slice(&floats), wgpu::BufferUsages::VERTEX), (floats.len() / 3) as u32));
    }

    pub(crate) fn texture_memory_bytes(&self) -> u64 {
        self.textures.values().map(|t| t.bytes).sum()
    }

    pub(crate) fn geometry_memory_bytes(&self) -> u64 {
        self.models
            .iter()
            .filter_map(|(_, m)| match m {
                ModelEntry::Mesh(model, _) => Some(model.geometry_bytes),
                _ => None,
            })
            .sum()
    }
}

/// The morph weights an instance starts with: per node with morph targets, the node's default
/// weights (or its mesh's), at the node's offset.
fn default_weights(data: &ModelData, offsets: &[Option<usize>], count: usize) -> Vec<f32> {
    let mut weights = vec![0.0; count];
    for (node, offset) in data.nodes.iter().zip(offsets) {
        if let Some(offset) = offset {
            let defaults = if node.default_morph_weights.is_empty() { node.mesh.and_then(|m| data.meshes.get(m)).map_or(&[][..], |m| &m.default_morph_weights[..]) } else { &node.default_morph_weights[..] };
            for (k, w) in defaults.iter().enumerate() {
                if let Some(slot) = weights.get_mut(offset + k) {
                    *slot = *w;
                }
            }
        }
    }
    weights
}

/// What making a model's GPU data needs: cloneable and sendable, so that a loading thread can
/// make a model's buffers, textures, materials and pipelines while the render thread draws
/// ([`crate::render::ModelUploader`]).
#[derive(Clone)]
pub(crate) struct ModelBuilder {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub(crate) material_layout: wgpu::BindGroupLayout,
    pub(crate) white: Arc<GpuTexture>,
    pub(crate) white_srgb: Arc<GpuTexture>,
    pub(crate) flat_normal: Arc<GpuTexture>,
    anisotropy: u16,
    pub(crate) factory: super::gpu::PipelineFactory,
    morph_layout: wgpu::BindGroupLayout,
}

impl ModelBuilder {
    /// Makes the GPU data of a model: geometry, materials, textures (through `texture`, which
    /// may share them) and the pipeline keys it draws with.
    pub(crate) fn build(&self, source: &ModelData, texture: &mut dyn FnMut(&Arc<crate::data::TextureData>) -> Arc<GpuTexture>) -> (GpuModel, ModelInfo, Vec<PipelineKey>) {
        let device = self.device.clone();
        let queue = self.queue.clone();
        let data = source;
        // Geometry.
        let vertices = &data.vertices;
        let mut vertex_bytes = Vec::with_capacity(vertices.len() * 32);
        for vertex in vertices.iter() {
            pack_vertex(vertex, &mut vertex_bytes);
        }
        let largest = data.meshes.iter().flat_map(|m| m.primitives.iter()).map(|p| p.vertex_count).max().unwrap_or(0);
        let index_format = if largest <= 65536 { wgpu::IndexFormat::Uint16 } else { wgpu::IndexFormat::Uint32 };
        // Large unskinned primitives are cut into spatial chunks (their triangles regrouped in
        // the index buffer), so that the parts of a big single model - a temple seen from
        // inside - that are behind the eyes are culled.
        let mut indices = data.indices.clone();
        let mut chunks: HashMap<(usize, usize), Vec<Chunk>> = HashMap::new();
        for (m, mesh) in data.meshes.iter().enumerate() {
            for (p, primitive) in mesh.primitives.iter().enumerate() {
                if primitive.skin_base_vertex.is_none() && primitive.index_count / 3 >= CHUNK_TRIANGLES {
                    chunks.insert((m, p), split_into_chunks(vertices, &mut indices, primitive));
                }
            }
        }
        let index_bytes: Vec<u8> = match index_format {
            wgpu::IndexFormat::Uint16 => indices.iter().flat_map(|i| (*i as u16).to_le_bytes()).collect(),
            wgpu::IndexFormat::Uint32 => indices.iter().flat_map(|i| i.to_le_bytes()).collect(),
        };
        let vertex_buffer = buffer_with(&device, &queue, &data.name, &vertex_bytes, wgpu::BufferUsages::VERTEX);
        let index_buffer = buffer_with(&device, &queue, &data.name, &index_bytes, wgpu::BufferUsages::INDEX);
        let mut geometry_bytes = (vertex_bytes.len() + index_bytes.len()) as u64;
        // The skin stream parallel to the vertices (zeros for unskinned primitives); 16-bit
        // joint numbers only when a skin has more than 256 joints (8 bits cover the rest and
        // keep the stream at 12 bytes a vertex).
        let wide_joints = data.skins.iter().any(|s| s.joints.len() > 256) || data.skin_vertices.iter().any(|s| s.joints.iter().any(|j| *j > 255));
        let skin_buffer = if data.skin_vertices.is_empty() {
            None
        } else {
            let mut parallel = vec![crate::data::ModelSkinVertex::default(); data.vertices.len()];
            for primitive in data.meshes.iter().flat_map(|m| m.primitives.iter()) {
                if let Some(skin_base) = primitive.skin_base_vertex {
                    for v in 0..primitive.vertex_count as usize {
                        parallel[primitive.base_vertex as usize + v] = data.skin_vertices[skin_base as usize + v];
                    }
                }
            }
            let mut bytes = Vec::with_capacity(parallel.len() * 16);
            for s in &parallel {
                pack_skin(s, wide_joints, &mut bytes);
            }
            geometry_bytes += bytes.len() as u64;
            Some(buffer_with(&device, &queue, &data.name, &bytes, wgpu::BufferUsages::VERTEX))
        };

        // TEXCOORD_1, a stream of its own (only for a model that has it: the 32-byte vertex keeps
        // one set).
        let uv1_buffer = data.meshes.iter().flat_map(|m| m.primitives.iter()).any(|p| p.has_tex_coord1).then(|| {
            let uv: Vec<f32> = data.vertices.iter().flat_map(|v| v.tex_coord1.to_array()).collect();
            geometry_bytes += (uv.len() * 4) as u64;
            buffer_with(&device, &queue, &data.name, bytemuck::cast_slice(&uv), wgpu::BufferUsages::VERTEX)
        });
        // Morph targets: per vertex of the model (absolute index) and target up to the model's
        // most targets K, a position and a normal delta (vec4 each); vertices of primitives
        // without targets stay zero. Read by the MORPHED variant with each record's weights.
        let most_targets = data.meshes.iter().map(|m| m.morph_target_count()).max().unwrap_or(0) as u32;
        let morph = (most_targets > 0).then(|| {
            let k = most_targets as usize;
            let mut deltas = vec![0.0f32; data.vertices.len() * k * 8];
            for primitive in data.meshes.iter().flat_map(|m| m.primitives.iter()) {
                for (t, target) in primitive.morph_targets.iter().enumerate().take(k) {
                    for v in 0..primitive.vertex_count as usize {
                        let at = ((primitive.base_vertex as usize + v) * k + t) * 8;
                        if let Some(d) = target.position_deltas.get(v) {
                            deltas[at..at + 3].copy_from_slice(&d.to_array());
                        }
                        if let Some(d) = target.normal_deltas.get(v) {
                            deltas[at + 4..at + 7].copy_from_slice(&d.to_array());
                        }
                    }
                }
            }
            geometry_bytes += (deltas.len() * 4) as u64;
            let buffer = buffer_with(&device, &queue, &data.name, bytemuck::cast_slice(&deltas), wgpu::BufferUsages::STORAGE);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics models morph"), layout: &self.morph_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
            (group, most_targets)
        });

        // Textures and materials (the default material last).
        let gpu_textures: Vec<Arc<GpuTexture>> = data.textures.iter().map(&mut *texture).collect();
        let mut materials = Vec::new();
        let all_materials: Vec<&ModelMaterial> = data.materials.iter().chain(std::iter::once(&data.default_material)).collect();
        for material in all_materials {
            materials.push(self.make_material(data, material, &gpu_textures));
        }

        // Mesh nodes.
        let rest = data.rest_pose();
        let mut mesh_nodes = Vec::new();
        for node in data.nodes.iter().filter(|n| n.in_scene) {
            let Some(mesh) = node.mesh.and_then(|m| data.meshes.get(m)) else {
                continue;
            };
            let skin = node.skin.filter(|s| *s < data.skins.len());
            let mut primitives = Vec::new();
            for (index, p) in mesh.primitives.iter().enumerate() {
                let whole = [(p.first_index, p.index_count, Aabb::new(p.bounds_min, p.bounds_max))];
                let parts = chunks.get(&(mesh.index, index)).map_or(&whole[..], |c| &c[..]);
                for (first_index, index_count, bounds) in parts {
                    primitives.push(GpuPrimitive {
                        material: p.material.filter(|m| *m < data.materials.len()).unwrap_or(data.materials.len()),
                        first_index: *first_index,
                        index_count: *index_count,
                        base_vertex: p.base_vertex as i32,
                        skinned: skin.is_some() && p.skin_base_vertex.is_some(),
                        morphed: !p.morph_targets.is_empty() && morph.is_some(),
                        center: bounds.center(),
                        bounds: *bounds,
                    });
                }
            }
            mesh_nodes.push(GpuMeshNode { node: node.index, skin, mesh: mesh.index, primitives });
        }
        let mut rest_joints = Vec::new();
        let mut matrices = Vec::new();
        for skin in 0..data.skins.len() {
            rest.joint_matrices(data, skin, &mut matrices);
            let mut rows = Vec::with_capacity(matrices.len() * 12);
            for m in &matrices {
                push_rows(&mut rows, m);
            }
            rest_joints.push(rows);
        }
        // The morph-weight layout of an instance (the player writes weights in it).
        let mut morph_offsets = Vec::with_capacity(data.nodes.len());
        let mut morph_count = 0;
        for node in &data.nodes {
            let targets = node.mesh.and_then(|m| data.meshes.get(m)).map_or(0, |m| m.morph_target_count());
            if targets > 0 {
                morph_offsets.push(Some(morph_count));
                morph_count += targets;
            } else {
                morph_offsets.push(None);
            }
        }
        // The pipelines it needs (made before it is drawn, not in the middle of a frame).
        let mut keys = Vec::new();
        for node in &mesh_nodes {
            for primitive in &node.primitives {
                for key in keys_for(&materials[primitive.material], primitive, uv1_buffer.is_some(), wide_joints) {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
        }
        let info = ModelInfo {
            name: source.name.clone(),
            bounds: data.bounds(),
            animated_bounds: data.animated_bounds(),
            triangles: data.triangle_count(),
            animations: data.animations.iter().map(|a| AnimationInfo { name: a.name.clone(), duration: a.duration() }).collect(),
            nodes: data.nodes.iter().map(|n| n.name.clone()).collect(),
            texture_bytes: gpu_textures.iter().map(|t| t.bytes).sum(),
            lod: None,
            warnings: data.warnings.clone(),
        };
        let model = GpuModel { rest_world: rest.world.clone(), data: posing_copy(source), vertex_buffer, skin_buffer, index_buffer, index_format, materials, mesh_nodes, rest_joints, geometry_bytes, _textures: gpu_textures, uv1_buffer, morph, wide_joints, morph_offsets, morph_count };
        (model, info, keys)
    }

    fn make_material(&self, data: &ModelData, material: &ModelMaterial, textures: &[Arc<GpuTexture>]) -> GpuMaterial {
        let slot_texture = |slot: &crate::data::ModelTextureSlot| slot.texture.and_then(|t| textures.get(t)).cloned();
        let base = slot_texture(&material.base_color_texture).unwrap_or_else(|| self.white_srgb.clone());
        let mr = slot_texture(&material.metallic_roughness_texture).unwrap_or_else(|| self.white.clone());
        let normal = slot_texture(&material.normal_texture);
        let occlusion = slot_texture(&material.occlusion_texture);
        let emissive = slot_texture(&material.emissive_texture).unwrap_or_else(|| self.white_srgb.clone());
        let sampler_info = [&material.base_color_texture, &material.normal_texture, &material.metallic_roughness_texture, &material.emissive_texture]
            .iter()
            .find_map(|slot| slot.sampler.and_then(|s| data.samplers.get(s)).copied())
            .unwrap_or_default();
        let sampler = self.sampler(&sampler_info);
        let t = material.base_color_texture.transform;
        let emissive_color = material.emissive_factor * material.emissive_strength;
        let head: [f32; 24] = [
            material.base_color_factor.x,
            material.base_color_factor.y,
            material.base_color_factor.z,
            material.base_color_factor.w,
            emissive_color.x,
            emissive_color.y,
            emissive_color.z,
            material.alpha_cutoff,
            material.metallic_factor,
            material.roughness_factor,
            material.normal_scale,
            material.occlusion_strength,
            // uv' = (M11 u + M21 v + M31, M12 u + M22 v + M32): C#'s Matrix3x2 order.
            t[0],
            t[2],
            t[4],
            0.0,
            t[1],
            t[3],
            t[5],
            0.0,
            if occlusion.is_some() { 1.0 } else { 0.0 },
            if material.unlit { 1.0 } else { 0.0 },
            0.0,
            0.0,
        ];
        let mut floats = [0.0f32; MATERIAL_FLOATS];
        floats[..24].copy_from_slice(&head);
        let slots = [&material.metallic_roughness_texture, &material.normal_texture, &material.occlusion_texture, &material.emissive_texture];
        for (k, slot) in slots.iter().enumerate() {
            floats[24 + k * 8..32 + k * 8].copy_from_slice(&slot_rows(&slot.transform));
        }
        let set = |slot: &crate::data::ModelTextureSlot| if slot.tex_coord == 1 { 1.0 } else { 0.0 };
        floats[56..60].copy_from_slice(&[set(&material.base_color_texture), set(slots[0]), set(slots[1]), set(slots[2])]);
        floats[60] = set(slots[3]);
        // The SLOT_UV variant only where a present slot samples TEXCOORD_1 or has a transform
        // other than the base colour slot's (glTF's common case - one transform, or none - keeps
        // the cheaper path that transforms once in the vertex stage).
        let all = [&material.base_color_texture, slots[0], slots[1], slots[2], slots[3]];
        // A slot counts when it names a texture of the model (the renderer samples exactly those).
        let uses_uv1 = all.iter().any(|s| s.texture.is_some() && s.tex_coord == 1);
        let slot_uv = uses_uv1 || all.iter().any(|s| s.texture.is_some() && s.transform != t);
        let uniform = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics models material", bytemuck::cast_slice(&floats), wgpu::BufferUsages::UNIFORM);
        let normal_view = normal.clone().unwrap_or_else(|| self.flat_normal.clone());
        let occlusion_view = occlusion.unwrap_or_else(|| self.white.clone());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics models material"),
            layout: &self.material_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&base.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&mr.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&normal_view.view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&occlusion_view.view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&emissive.view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        });
        let bound = [base.clone(), mr.clone(), normal_view.clone(), occlusion_view.clone(), emissive.clone()];
        let own_present = [material.base_color_texture.texture.is_some(), material.metallic_roughness_texture.texture.is_some(), normal.is_some(), floats[20] > 0.5, material.emissive_texture.texture.is_some()];
        GpuMaterial { bind_group, alpha: material.alpha_mode, double_sided: material.double_sided, normal_map: normal.is_some(), unlit: material.unlit, uniform, floats, slot_uv, uses_uv1, own: bound.clone(), bound, own_present, sampler }
    }

    pub(crate) fn sampler(&self, info: &SamplerInfo) -> wgpu::Sampler {
        create_sampler(&self.device, info, self.anisotropy)
    }
}

/// A slot transform (C#'s Matrix3x2 order: M11, M12, M21, M22, M31, M32) as the two rows the
/// shader takes: uv' = (M11 u + M21 v + M31, M12 u + M22 v + M32).
pub(crate) fn slot_rows(t: &[f32; 6]) -> [f32; 8] {
    [t[0], t[2], t[4], 0.0, t[1], t[3], t[5], 0.0]
}

/// The pipeline key a primitive of a material draws with (faces 0, not faded, one pass).
pub(crate) fn base_key(material: &GpuMaterial, primitive: &GpuPrimitive, has_uv1: bool, wide_joints: bool) -> PipelineKey {
    PipelineKey {
        skinned: primitive.skinned,
        alpha: material.alpha,
        double_sided: material.double_sided,
        foliage: material.alpha == MaterialAlphaMode::Mask && material.double_sided,
        normal_map: material.normal_map,
        unlit: material.unlit,
        faces: 0,
        faded: false,
        stage: 0,
        mirrored: false,
        slot_uv: material.slot_uv,
        uv1: material.slot_uv && material.uses_uv1 && has_uv1,
        morphed: primitive.morphed,
        wide_joints: primitive.skinned && wide_joints,
        local_lights: false,
        shadows: false,
        image_light: false,
        hdr: false,
        // The default operator (Filmic), so that the pipelines a loading thread makes are the
        // ones a scene with the default tone mapping draws with.
        tone: 2,
        multiview: false,
        dither: false,
    }
}

/// The pipeline keys a primitive of a material may draw with (made when the model is made;
/// mirrored and faded variants are made on first use).
fn keys_for(material: &GpuMaterial, primitive: &GpuPrimitive, has_uv1: bool, wide_joints: bool) -> Vec<PipelineKey> {
    let base = base_key(material, primitive, has_uv1, wide_joints);
    if material.alpha == MaterialAlphaMode::Blend && material.double_sided {
        vec![PipelineKey { faces: 1, ..base }, PipelineKey { faces: 2, ..base }]
    } else if material.alpha == MaterialAlphaMode::Blend {
        vec![base]
    } else {
        vec![base, PipelineKey { stage: 1, ..base }, PipelineKey { stage: 2, ..base }]
    }
}

/// The part of the model data the GPU model keeps for posing: nodes, skins, clips and the
/// meshes' descriptions; no vertices, indices or texture pixels (those live on the GPU).
fn posing_copy(data: &ModelData) -> ModelData {
    // A node with a morphed mesh always carries one default weight per target (the mesh's
    // defaults, or 0): the animation player sizes a node's weights by them, and a blob whose
    // nodes leave them empty must still animate.
    let mut nodes = data.nodes.clone();
    for node in &mut nodes {
        if let Some(mesh) = node.mesh.and_then(|m| data.meshes.get(m)) {
            let targets = mesh.morph_target_count();
            if node.default_morph_weights.len() != targets {
                let source = if node.default_morph_weights.is_empty() { &mesh.default_morph_weights } else { &node.default_morph_weights };
                node.default_morph_weights = source.iter().copied().chain(std::iter::repeat(0.0)).take(targets).collect();
            }
        }
    }
    ModelData {
        name: data.name.clone(),
        vertices: Vec::new(),
        indices: Vec::new(),
        skin_vertices: Vec::new(),
        meshes: data.meshes.clone(),
        materials: data.materials.clone(),
        default_material: data.default_material.clone(),
        nodes,
        root_nodes: data.root_nodes.clone(),
        skins: data.skins.clone(),
        animations: data.animations.clone(),
        textures: Vec::new(),
        samplers: data.samplers.clone(),
        extensions_used: data.extensions_used.clone(),
        warnings: data.warnings.clone(),
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::{choose_level, split_into_chunks};
    use crate::data::{ModelPrimitive, ModelVertex};

    #[test]
    fn a_large_primitive_is_cut_into_chunks_that_keep_every_triangle() {
        // A 20 x 20 grid of quads on the ground (800 triangles), indices after 6 others.
        let n = 20;
        let vertices: Vec<ModelVertex> = (0..=n).flat_map(|z| (0..=n).map(move |x| ModelVertex { position: Vec3::new(x as f32, 0.0, z as f32), ..ModelVertex::default() })).collect();
        let mut indices = vec![9u32; 6];
        for z in 0..n {
            for x in 0..n {
                let i = z * (n + 1) + x;
                indices.extend_from_slice(&[i, i + n + 1, i + 1, i + 1, i + n + 1, i + n + 2]);
            }
        }
        let original: Vec<[u32; 3]> = indices[6..].as_chunks::<3>().0.to_vec();
        let primitive = ModelPrimitive { index: 0, material: None, first_index: 6, index_count: (indices.len() - 6) as u32, base_vertex: 0, vertex_count: vertices.len() as u32, skin_base_vertex: None, bounds_min: Vec3::ZERO, bounds_max: Vec3::new(20.0, 0.0, 20.0), has_vertex_colors: false, has_tex_coord1: false, has_tangents: false, tangents_generated: false, normals_generated: false, morph_targets: Vec::new() };
        let chunks = split_into_chunks(&vertices, &mut indices, &primitive);
        assert_eq!(chunks.len(), 16);
        assert_eq!(&indices[..6], &[9; 6], "indices outside the primitive are untouched");
        assert_eq!(chunks.iter().map(|c| c.1).sum::<u32>(), primitive.index_count);
        let mut after: Vec<[u32; 3]> = indices[6..].as_chunks::<3>().0.to_vec();
        let mut before = original;
        after.sort();
        before.sort();
        assert_eq!(after, before, "the same triangles, regrouped");
        for (first, count, bounds) in &chunks {
            assert!(bounds.size().x <= 6.0 && bounds.size().z <= 6.0, "a chunk is a quarter of the side: {bounds:?}");
            assert!(*first >= 6 && first + count <= indices.len() as u32);
        }
    }

    #[test]
    fn the_level_of_detail_switch_has_hysteresis() {
        // Two levels: near to 30 m, far to 1000 m; a band of 4 m.
        let boundaries = [30.0, 1000.0];
        let mut level = 0;
        let mut switched_at = None;
        for d in 0..60 {
            let next = choose_level(level, d as f32, &boundaries, 4.0);
            if next == 1 && level == 0 {
                switched_at = Some(d);
            }
            level = next;
        }
        assert_eq!(switched_at, Some(33), "walking away: near until past 32 m");
        let mut back_at = None;
        for d in (0..60).rev() {
            let next = choose_level(level, d as f32, &boundaries, 4.0);
            if next == 0 && level == 1 {
                back_at = Some(d);
            }
            level = next;
        }
        assert_eq!(back_at, Some(27), "walking back: far until below 28 m");
        let mut level = 1;
        for i in 0..100 {
            level = choose_level(level, 30.0 + if i % 2 == 0 { 1.5 } else { -1.5 }, &boundaries, 4.0);
            assert_eq!(level, 1, "jitter around the switch does not flicker");
        }
        assert_eq!(choose_level(1, 2000.0, &boundaries, 4.0), 2, "beyond the last level: not drawn");
        assert_eq!(choose_level(0, 50.0, &[10.0, 20.0, 40.0, 80.0], 0.0), 3, "several levels at once");
    }
}

/// The number of a tone operator in tone.wgsl.
pub(crate) fn tone_code(operator: ToneMapOperator) -> f32 {
    match operator {
        ToneMapOperator::None => 0.0,
        ToneMapOperator::Filmic => 1.0,
        ToneMapOperator::AcesFitted => 2.0,
        ToneMapOperator::KhronosPbrNeutral => 3.0,
        ToneMapOperator::Reinhard => 4.0,
    }
}

/// A linear clamping sampler (the image light's).
fn shadow_sampler_plain(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics environment"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() })
}
