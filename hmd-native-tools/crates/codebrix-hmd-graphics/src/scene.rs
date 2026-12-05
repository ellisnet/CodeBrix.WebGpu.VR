//! [`Scene`]: the retained 3D scene of a VR session, drawn for two eyes (the type's
//! documentation describes it).

use std::sync::Arc;
use std::sync::mpsc;

use glam::{Mat4, Vec2, Vec3};

use codebrix_hmd_gpu::GpuContext;

use crate::animation::{AnimationLoopMode, AnimationPlayer};
use crate::bounds::Aabb;
use crate::cbmd::ModelDataSet;
use crate::data::{ModelData, ModelTextureKind, NodeTransform};
use crate::error::GraphicsError;
use crate::images::{AnimatedTexture, AnimatedTextureInfo, AnimatedTextureOptions};
use crate::environment::{EnvironmentBaker, EnvironmentInfo, EnvironmentOptions, FloatImage, GpuEnvironment, ImageLighting, ProceduralSkyOptions, Skybox};
use crate::effects::{Glow, GlowFacing, GlowLayerOptions, GlowRenderer, ParticleEmitter, ParticleRenderer, ParticleSettings, ParticleStretch, ParticleSystemInfo, ParticleSystemOptions};
use crate::ids::{EnvironmentId, GlowLayerId, GroundId, InstanceId, MaterialId, MeshId, MeshInstanceId, ModelId, ParticleSystemId, Slots, SpriteCanvasId, TextureId};
use crate::sprites::{SpriteCanvasOptions, SpriteCanvases, SpriteList};
use crate::meshes::renderer::{MeshInstance, MeshRenderer};
use crate::meshes::{LitMaterial, MeshData};
use crate::render::gpu::GpuTexture;
use crate::render::models::{ModelRenderer, SkyboxGpu};
use crate::render::models::BOTH_EYES;
use crate::render::multiview::{MultiviewMode, both_views};
use crate::render::post::{BloomSettings, PostProcess};
use crate::render::{ModelInfo, ModelUploader, PreparedModel, RendererOptions, UploadPace};
use crate::settings::{EyeCamera, FadeSettings, Fog, FrameStats, GroundSettings, InstanceLook, Lighting, LodLevel, QualitySettings, SkySettings, ToneMapOperator};
use crate::textures::{PixelRect, TextureEntry, TextureOptions, make_texture};

/// What the scene draws into, fixed when it is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneOptions {
    /// The colour format of the eye targets (the runtime's eye textures: `Rgba8UnormSrgb`).
    pub color_format: wgpu::TextureFormat,
    /// The depth format of the scene's depth buffer (`Depth32Float`).
    pub depth_format: wgpu::TextureFormat,
    /// Samples per pixel: 1 or 4 (4x MSAA, resolved into the eye target; alpha-tested foliage
    /// then uses alpha-to-coverage).
    pub sample_count: u32,
    /// The anisotropic filtering of textures (1: off; up to 16; default 4).
    pub max_anisotropy: u16,
}

impl Default for SceneOptions {
    fn default() -> SceneOptions {
        let r = RendererOptions::default();
        SceneOptions { color_format: r.color_format, depth_format: r.depth_format, sample_count: r.sample_count, max_anisotropy: r.max_anisotropy }
    }
}

/// Something the scene reports after a frame ([`Scene::take_events`]).
#[derive(Clone, Debug, PartialEq)]
pub enum SceneEvent {
    /// A model loaded with [`Scene::load_model`] is ready to draw (`Ok`), or could not be made
    /// (`Err` with the reason; its instances are never drawn).
    ModelReady {
        /// The model.
        model: ModelId,
        /// Ready, or why not.
        result: Result<(), String>,
    },
    /// A clip played with [`AnimationLoopMode::Once`] reached its end on an instance (it holds
    /// its last frame).
    ClipFinished {
        /// The instance.
        instance: InstanceId,
        /// The finished state's id ([`crate::AnimationState::id`]).
        state: u32,
        /// The clip's index in the model's animations.
        clip: usize,
    },
}

/// What a ray hit ([`Scene::ray_cast`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RayTarget {
    /// A model instance.
    Instance(InstanceId),
    /// A mesh instance.
    MeshInstance(MeshInstanceId),
}

/// A ray's nearest hit ([`Scene::ray_cast`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// What was hit.
    pub target: RayTarget,
    /// Metres from the ray's origin (0 when the origin is inside the bounds).
    pub distance: f32,
    /// Where the ray enters the bounds (the origin when it starts inside).
    pub point: Vec3,
}

/// The distance along a unit ray to where it enters a box (0 inside), or None (the slab test).
fn ray_box(origin: Vec3, dir: Vec3, b: &Aabb) -> Option<f32> {
    if b.is_empty() {
        return None;
    }
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for axis in 0..3 {
        let (o, d, lo, hi) = (origin[axis], dir[axis], b.min[axis], b.max[axis]);
        if d.abs() < 1e-12 {
            if o < lo || o > hi {
                return None;
            }
            continue;
        }
        let (t1, t2) = ((lo - o) / d, (hi - o) / d);
        near = near.max(t1.min(t2));
        far = far.min(t1.max(t2));
        if near > far {
            return None;
        }
    }
    Some(near)
}

/// One playing animation state as the scene publishes it after each frame
/// ([`Scene::animation_snapshot`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationStateSnapshot {
    /// The state's id.
    pub id: u32,
    /// The clip's index.
    pub clip: usize,
    /// The playhead, clip seconds.
    pub time: f32,
    /// The playhead as a fraction of the clip's duration.
    pub normalized_time: f32,
    /// The blend weight now.
    pub weight: f32,
    /// True while a fade runs.
    pub is_fading: bool,
    /// How often a looping clip has wrapped.
    pub loop_count: u32,
    /// True once a once-clip reached its end.
    pub is_finished: bool,
    /// The loop mode.
    pub loop_mode: AnimationLoopMode,
    /// The blend layer.
    pub layer: i32,
}

/// A job for the loading thread: a blob, the model ids reserved for its models, the pace.
struct LoadJob {
    blob: Arc<[u8]>,
    models: Vec<ModelId>,
    pace: Option<UploadPace>,
}

/// The loading thread and its two channels.
struct Loader {
    jobs: mpsc::Sender<LoadJob>,
    done: mpsc::Receiver<(ModelId, Result<PreparedModel, GraphicsError>)>,
}

impl Loader {
    fn start(uploader: ModelUploader) -> Loader {
        let (jobs, job_rx) = mpsc::channel::<LoadJob>();
        let (done_tx, done) = mpsc::channel();
        // A thread name of at most 15 bytes (the Linux limit).
        let spawned = std::thread::Builder::new().name("hmd-model-load".into()).spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let models = ModelDataSet::read(&job.blob).and_then(|set| {
                    let textures = ModelData::blob_textures(&set);
                    (0..set.models.len()).map(|i| ModelData::from_blob(&set, i, &textures)).collect::<Result<Vec<_>, _>>()
                });
                match models {
                    Ok(models) => {
                        for (id, data) in job.models.iter().zip(&models) {
                            let prepared = uploader.upload(data, job.pace);
                            if done_tx.send((*id, Ok(prepared))).is_err() {
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        for id in &job.models {
                            if done_tx.send((*id, Err(e.clone()))).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        });
        if spawned.is_err() {
            // Without a thread the jobs are never taken: the models stay pending. This happens
            // only when the system refuses a thread at all.
        }
        Loader { jobs, done }
    }
}

/// Depth and multisample buffers for one target size.
struct Targets {
    size: (u32, u32),
    /// The depth can be sampled (the water's capture reads it).
    sampled: bool,
    /// 1, or 2 for a one-pass (multiview) frame (2D-array views of both layers).
    layers: u32,
    depth: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
}

/// The fade overlay: its pipeline and uniform, made when a fade is first set.
struct FadePass {
    pipeline: wgpu::RenderPipeline,
    /// The same for the HDR path's target.
    pipeline_hdr: wgpu::RenderPipeline,
    /// The one-pass (multiview) twins of both, made with the first multiview frame.
    multiview: Option<(wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    layout: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
}

const FADE_SHADER: &str = "struct Fade { color: vec4<f32> };\n@group(0) @binding(0) var<uniform> fade: Fade;\n@vertex fn vs_fade(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {\n    let xy = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - vec2<f32>(1.0);\n    return vec4<f32>(xy, 0.0, 1.0);\n}\n@fragment fn fs_fade() -> @location(0) vec4<f32> { return fade.color; }\n";

/// [`Scene`]: the retained 3D scene of a VR session, drawn for two eyes.
///
/// The application (through the session) CREATES resources and gets ids back - textures,
/// meshes, lit materials, mesh instances, models, model instances, grounds - SETS their
/// properties and the scene's state (lighting, sky, fog, fade, quality), and DESTROYS them; it
/// never draws. Once per frame the runtime's frame loop calls [`Scene::prepare`] with the scene
/// time and both eyes' cameras (everything that does not depend on the eye happens there, once),
/// then records each eye with [`Scene::render_eye`] (or [`Scene::draw_eye`] into a pass it began).
/// Events the frame produced (a model finished loading, a once-clip finished) are collected with
/// [`Scene::take_events`].
///
/// The calls are grouped as the native interface groups them: textures ([`Scene::create_texture`],
/// [`Scene::update_texture`], [`Scene::destroy_texture`]); meshes and materials
/// ([`Scene::create_mesh`], [`Scene::create_material`], [`Scene::set_material`]); mesh instances
/// ([`Scene::create_mesh_instance`] and its setters); models ([`Scene::add_model`],
/// [`Scene::load_model`], [`Scene::create_lod_model`], [`Scene::model_info`],
/// [`Scene::set_model_draw_distance`], [`Scene::remove_model`]); model instances
/// ([`Scene::create_instance`], [`Scene::set_instance_world`], [`Scene::set_instance_look`], ...);
/// animation ([`Scene::animation`] hands out the instance's [`AnimationPlayer`],
/// [`Scene::animation_snapshot`] reads its states); environment ([`Scene::set_lighting`],
/// [`Scene::set_sky`], [`Scene::set_fog`], [`Scene::set_fade`], [`Scene::create_ground`],
/// [`Scene::use_ground`], [`Scene::set_quality`], [`Scene::set_eye_mask`]); the frame
/// ([`Scene::prepare`], [`Scene::render_eye`], [`Scene::draw_eye`], [`Scene::take_events`],
/// [`Scene::stats`]).
///
/// Every call with a stale or unknown id does nothing and says so by its result (false, None or
/// an error), never panics. Nothing here is thread-safe by itself: the session applies commands
/// and draws from one thread (the render thread); only model loading runs elsewhere (a loading
/// thread the scene owns).
///
/// COST WHEN UNUSED: pipelines are made on first use (a scene without meshes never compiles the
/// mesh shader; the fade pipeline exists only once a fade was set), a frame without mesh
/// instances uploads nothing for them, the loading thread starts with the first
/// [`Scene::load_model`], players exist only for instances whose animation was asked for, and
/// only instances drawn within the animation distance are sampled.
pub struct Scene {
    gpu: GpuContext,
    options: SceneOptions,
    textures: Slots<TextureId, TextureEntry>,
    models: ModelRenderer,
    meshes: MeshRenderer,
    fade: FadeSettings,
    fade_pass: Option<FadePass>,
    /// Baked environments, the baker, and which environment lights and is shown.
    environments: Slots<EnvironmentId, GpuEnvironment>,
    baker: Option<EnvironmentBaker>,
    image_lighting: Option<ImageLighting>,
    skybox: Option<Skybox>,
    /// The HDR path: on with `hdr` or with bloom.
    hdr: bool,
    bloom: Option<BloomSettings>,
    post: Option<PostProcess>,
    /// Glow layers (made on first use).
    glows: Option<GlowRenderer>,
    /// The animated textures, by the scene texture that shows them.
    animated: std::collections::HashMap<TextureId, AnimatedTexture>,
    /// Water: wave fields, masks, surfaces (made on first use).
    water: Option<crate::water::WaterRenderer>,
    /// Sprite canvases (made on first use).
    canvases: Option<SpriteCanvases>,
    /// Particle systems (made on first use).
    particles: Option<ParticleRenderer>,
    /// The frame's work before the eye passes (compute steps, copies, offscreen passes) has
    /// been recorded (reset by `prepare`).
    frame_work_recorded: bool,
    targets: Option<Targets>,
    /// The eye passes draw the fade ([`Scene::set_fade_drawn`]).
    fade_drawn: bool,
    /// Times the stages inside the scene's own passes ([`Scene::set_pass_timer`]).
    pass_timer: Option<Arc<codebrix_hmd_gpu::PassTimer>>,
    /// The last prepare's CPU time by stage ([`Scene::prepare_breakdown_ms`]).
    prepare_ms: [f32; 4],
    /// The loading thread also makes the one-pass twins of the models' pipelines.
    premake_multiview: Arc<std::sync::atomic::AtomicBool>,
    /// A caller draws after the eyes against their depth ([`Scene::render_eye_then`]): a
    /// multisampled depth buffer is made readable.
    overlay_depth: bool,
    /// The multiview setting, and whether the last `prepare` made a one-pass frame.
    multiview_mode: MultiviewMode,
    multiview_now: bool,
    loader: Option<Loader>,
    events: Vec<SceneEvent>,
    stats: FrameStats,
}

impl Scene {
    /// A scene on the session's GPU.
    pub fn new(gpu: &GpuContext, options: SceneOptions) -> Scene {
        let renderer_options = RendererOptions { color_format: options.color_format, depth_format: options.depth_format, sample_count: options.sample_count, max_anisotropy: options.max_anisotropy };
        let models = ModelRenderer::new(gpu.device(), gpu.queue(), renderer_options);
        let options = SceneOptions { sample_count: models.options.sample_count, ..options };
        let meshes = MeshRenderer::new(gpu.device(), gpu.queue(), options.color_format, options.depth_format, options.sample_count, options.max_anisotropy, &models.builder.white_srgb);
        Scene { gpu: gpu.clone(), options, textures: Slots::default(), models, meshes, fade: FadeSettings::default(), fade_pass: None, environments: Slots::default(), baker: None, image_lighting: None, skybox: None, hdr: false, bloom: None, post: None, glows: None, animated: std::collections::HashMap::new(), water: None, canvases: None, particles: None, frame_work_recorded: false, fade_drawn: true, pass_timer: None, prepare_ms: [0.0; 4], premake_multiview: Arc::new(std::sync::atomic::AtomicBool::new(false)), overlay_depth: false, targets: None, multiview_mode: MultiviewMode::Off, multiview_now: false, loader: None, events: Vec::new(), stats: FrameStats::default() }
    }

    /// The options it was made with (the sample count as used: 1 or 4).
    pub fn options(&self) -> &SceneOptions {
        &self.options
    }

    // --------------------------------------------------------------------------- textures

    /// A texture from RGBA8 pixels (rows top to bottom, `width * height * 4` bytes; sRGB-encoded
    /// colour or linear data as `options.srgb` says; straight alpha).
    pub fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8], options: &TextureOptions) -> Result<TextureId, GraphicsError> {
        let entry = make_texture(self.gpu.device(), self.gpu.queue(), width, height, pixels, options)?;
        Ok(self.textures.insert(entry))
    }

    /// Adds a texture made on another thread ([`crate::PreparedTexture::new`] with this scene's
    /// device and queue, which [`Scene::gpu`] gives): the render thread only records it. None
    /// when it was taken already.
    pub fn insert_texture(&mut self, prepared: &crate::PreparedTexture) -> Option<TextureId> {
        prepared.take().map(|entry| self.textures.insert(entry))
    }

    /// True when the frame prepared last must be drawn by the scene's own passes
    /// ([`Scene::render_eye`] / [`Scene::render_eyes`]) rather than [`Scene::draw_eye`] into a
    /// caller's pass: the HDR path (an HDR tone operator, or bloom) or a water surface.
    pub fn needs_own_passes(&self) -> bool {
        self.models.hdr || self.water.as_ref().is_some_and(|w| w.has_surfaces())
    }

    /// Writes new pixels into a texture: a rectangle of it (`rect`), or all of it (None). A
    /// mipmapped texture's chain is made again.
    pub fn update_texture(&mut self, id: TextureId, rect: Option<PixelRect>, pixels: &[u8]) -> Result<(), GraphicsError> {
        if self.animated.contains_key(&id) {
            return Err(GraphicsError::new("An animated texture's picture follows its frames; it cannot be written (make a new animated texture instead)."));
        }
        let queue = self.gpu.queue().clone();
        let entry = self.textures.get_mut(id).ok_or_else(|| GraphicsError::new("No such texture (it was destroyed, or the id is not a texture's)."))?;
        entry.update(&queue, rect, pixels)
    }

    /// Destroys a texture. Materials and grounds made with it keep showing it until they are
    /// changed or destroyed (they hold the GPU texture). False for an unknown id.
    pub fn destroy_texture(&mut self, id: TextureId) -> bool {
        self.animated.remove(&id);
        self.textures.remove(id).is_some()
    }

    /// An ANIMATED texture from equally sized RGBA8 frames (rows top to bottom, `width * height *
    /// 4` bytes each; straight alpha) shown for `options.frame_durations` (or the default
    /// duration) (C#: `GraphicsContext.CreateAnimatedTexture`; the frames decoded by the managed
    /// side). The id is an ordinary texture's: use it as a material's, a ground's, a particle
    /// system's or a sprite's texture, and it shows the frame the scene time asks for (counted
    /// from the first frame after it was made, or after [`Scene::restart_animated_texture`]).
    /// Every frame is uploaded once; a frame change costs one GPU copy, recorded with the frame's
    /// work ([`Scene::render_shadows`]). It cannot be written with [`Scene::update_texture`];
    /// [`Scene::destroy_texture`] destroys it.
    pub fn create_animated_texture(&mut self, width: u32, height: u32, frames: &[&[u8]], options: &AnimatedTextureOptions) -> Result<TextureId, GraphicsError> {
        let max_layers = self.gpu.limits().max_texture_array_layers;
        let (animation, gpu) = AnimatedTexture::new(self.gpu.device(), self.gpu.queue(), max_layers, width, height, frames, options)?;
        let texture_options = TextureOptions { srgb: options.srgb, mipmaps: options.mipmaps, alpha_cutoff: None, label: options.label.clone() };
        let id = self.textures.insert(TextureEntry::from_gpu(Arc::new(gpu), width, height, texture_options));
        self.animated.insert(id, animation);
        Ok(id)
    }

    /// What an animated texture is and which frame it shows (None: not an animated texture).
    pub fn animated_texture_info(&self, id: TextureId) -> Option<AnimatedTextureInfo> {
        self.animated.get(&id).map(AnimatedTexture::info)
    }

    /// The duration of frame `frame` in seconds (C#: `GetFrameDuration`).
    pub fn animated_texture_frame_duration(&self, id: TextureId, frame: usize) -> Option<f64> {
        self.animated.get(&id)?.frame_duration(frame)
    }

    /// The frame shown after `elapsed` seconds of playback under the texture's loop mode (C#:
    /// `GetFrameIndex`; a negative time counts as zero).
    pub fn animated_texture_frame_index(&self, id: TextureId, elapsed: f64) -> Option<usize> {
        self.animated.get(&id).map(|a| a.frame_index(elapsed))
    }

    /// Changes how an animated texture continues after its last frame (C#: `LoopMode`).
    pub fn set_animated_texture_loop_mode(&mut self, id: TextureId, loop_mode: crate::AnimationLoopMode) -> bool {
        self.animated.get_mut(&id).map(|a| a.loop_mode = loop_mode).is_some()
    }

    /// Starts an animated texture's playback again from its first frame at the next frame.
    pub fn restart_animated_texture(&mut self, id: TextureId) -> bool {
        self.animated.get_mut(&id).map(AnimatedTexture::restart).is_some()
    }

    /// A texture's size in pixels.
    pub fn texture_size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.textures.get(id).map(|t| (t.width, t.height))
    }

    fn texture(&self, id: Option<TextureId>) -> Result<Option<Arc<GpuTexture>>, GraphicsError> {
        match id {
            None => Ok(None),
            Some(id) => self.textures.get(id).map(|t| Some(t.gpu.clone())).ok_or_else(|| GraphicsError::new("A texture named here does not exist (it was destroyed, or the id is not a texture's).")),
        }
    }

    // ---------------------------------------------------------------- meshes and materials

    /// A mesh from CPU geometry (C#: `GraphicsContext.CreateMesh`).
    pub fn create_mesh(&mut self, data: &MeshData) -> Result<MeshId, GraphicsError> {
        self.meshes.create_mesh(data)
    }

    /// Destroys a mesh; its instances stop drawing. False for an unknown id.
    pub fn destroy_mesh(&mut self, id: MeshId) -> bool {
        self.meshes.meshes.remove(id).is_some()
    }

    /// A mesh's bounds (model space) and vertex count.
    pub fn mesh_info(&self, id: MeshId) -> Option<(Aabb, u32)> {
        self.meshes.meshes.get(id).map(|m| (m.bounds, m.vertex_count))
    }

    /// A lit material (C#: `GraphicsContext.CreateMaterial`).
    pub fn create_material(&mut self, material: &LitMaterial) -> Result<MaterialId, GraphicsError> {
        let texture = self.texture(material.texture)?;
        Ok(self.meshes.create_material(material, texture.as_deref()))
    }

    /// Changes a material (every instance that uses it shows the change from the next frame).
    pub fn set_material(&mut self, id: MaterialId, material: &LitMaterial) -> Result<(), GraphicsError> {
        let texture = self.texture(material.texture)?;
        if self.meshes.set_material(id, material, texture.as_deref()) { Ok(()) } else { Err(GraphicsError::new("No such material.")) }
    }

    /// A material's current values.
    pub fn material(&self, id: MaterialId) -> Option<LitMaterial> {
        self.meshes.materials.get(id).map(|m| m.desc)
    }

    /// Destroys a material; instances that use it stop drawing. False for an unknown id.
    pub fn destroy_material(&mut self, id: MaterialId) -> bool {
        self.meshes.materials.remove(id).is_some()
    }

    // -------------------------------------------------------------------- mesh instances

    /// Places a mesh with a material at `world` (model to world); it is drawn from the next
    /// frame until destroyed (C#: `Scene.CreateMeshInstance`).
    pub fn create_mesh_instance(&mut self, mesh: MeshId, material: MaterialId, world: Mat4) -> MeshInstanceId {
        self.meshes.instances.insert(MeshInstance { mesh, material, world, visible: true })
    }

    /// Moves a mesh instance. False for an unknown id.
    pub fn set_mesh_instance_world(&mut self, id: MeshInstanceId, world: Mat4) -> bool {
        self.meshes.instances.get_mut(id).map(|i| i.world = world).is_some()
    }

    /// Shows or hides a mesh instance (a hidden one costs nothing). False for an unknown id.
    pub fn set_mesh_instance_visible(&mut self, id: MeshInstanceId, visible: bool) -> bool {
        self.meshes.instances.get_mut(id).map(|i| i.visible = visible).is_some()
    }

    /// Gives a mesh instance another material. False for an unknown id.
    pub fn set_mesh_instance_material(&mut self, id: MeshInstanceId, material: MaterialId) -> bool {
        self.meshes.instances.get_mut(id).map(|i| i.material = material).is_some()
    }

    /// A mesh instance's world transform as last set (None for an unknown id).
    pub fn mesh_instance_world(&self, id: MeshInstanceId) -> Option<Mat4> {
        self.meshes.instances.get(id).map(|i| i.world)
    }

    /// Removes a mesh instance. False for an unknown id.
    pub fn destroy_mesh_instance(&mut self, id: MeshInstanceId) -> bool {
        self.meshes.instances.remove(id).is_some()
    }

    // ----------------------------------------------------------------------------- models

    /// Uploads a model on this thread (blocking: geometry, textures with their mip chains,
    /// materials, pipelines) and adds it. For a large model use [`Scene::load_model`].
    pub fn add_model(&mut self, data: &ModelData) -> ModelId {
        self.models.add_model(data)
    }

    /// Loads every model of a CBMD blob on the scene's loading thread, paced by `pace` (None: as
    /// fast as possible): the blob is checked here (an error comes back at once), the ids of its
    /// models are returned at once, and each model is made and uploaded on the loading thread; a
    /// [`SceneEvent::ModelReady`] follows for each. Instances may be created before: they are
    /// drawn from the frame their model is ready. Textures are shared between the models of one
    /// blob (put models that share textures into one blob).
    pub fn load_model(&mut self, blob: Arc<[u8]>, pace: Option<UploadPace>) -> Result<Vec<ModelId>, GraphicsError> {
        let count = ModelDataSet::read(&blob)?.models.len();
        let models: Vec<ModelId> = (0..count).map(|_| self.models.reserve_model()).collect();
        if self.loader.is_none() {
            let uploader = ModelUploader { builder: self.models.builder.clone(), device: self.gpu.device().clone(), queue: self.gpu.queue().clone(), multiview: self.premake_multiview.clone() };
            self.loader = Some(Loader::start(uploader));
        }
        let job = LoadJob { blob, models: models.clone(), pace };
        if self.loader.as_ref().expect("started above").jobs.send(job).is_err() {
            return Err(GraphicsError::new("The model loading thread has stopped; the models cannot be loaded."));
        }
        Ok(models)
    }

    /// Adds the models the loading thread finished (called by [`Scene::prepare`]).
    fn poll_loads(&mut self) {
        let Some(loader) = &self.loader else {
            return;
        };
        let finished: Vec<_> = loader.done.try_iter().collect();
        for (id, made) in finished {
            let result = made.as_ref().map(|_| ()).map_err(|e| e.to_string());
            if self.models.complete_model(id, made) {
                self.events.push(SceneEvent::ModelReady { model: id, result });
            }
        }
    }

    /// Waits until every model loading has finished and adds them (for tests and offscreen
    /// reviews; a frame loop never waits). Gives up after `timeout`.
    pub fn wait_for_loads(&mut self, timeout: std::time::Duration) -> bool {
        let begun = std::time::Instant::now();
        loop {
            self.poll_loads();
            let pending = self.models.models.iter().any(|(_, m)| matches!(m, crate::render::models::ModelEntry::Pending));
            if !pending {
                return true;
            }
            if begun.elapsed() > timeout {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// How many models are still being made on the loading thread (not ready and not failed).
    pub fn pending_model_count(&self) -> usize {
        self.models.models.iter().filter(|(_, m)| matches!(m, crate::render::models::ModelEntry::Pending)).count()
    }

    /// True while a model is being made on the loading thread (not ready, not failed).
    pub fn model_is_pending(&self, model: ModelId) -> bool {
        matches!(self.models.models.get(model), Some(crate::render::models::ModelEntry::Pending))
    }

    /// True once a model can be drawn (a level-of-detail model: once made).
    pub fn model_is_ready(&self, model: ModelId) -> bool {
        self.models.is_ready(model)
    }

    /// A level-of-detail model of `levels` (nearest first; each a ready model) with a hysteresis
    /// band of `hysteresis` metres around each switch distance. Its instances draw the level
    /// their distance asks for; clips are played by number on whichever level is drawn (the
    /// levels of one thing have the same clips).
    pub fn create_lod_model(&mut self, levels: &[LodLevel], hysteresis: f32) -> Result<ModelId, GraphicsError> {
        self.models.create_lod_model(levels, hysteresis, 0.0)
    }

    /// A level-of-detail model whose levels CROSS-FADE (C#: `LodInstance.FadeBand`): near the end
    /// of each level's distance, over `fade_band` (0 to 1) of it, the level fades out while the
    /// next fades in, each drawn with complementary dither patterns (a pixel is drawn by exactly
    /// one of them; the managed side's `LodDither` pattern); the last level fades out at its
    /// distance. The distance followed has a slack of `hysteresis` metres divided by the first
    /// level's distance as a fraction (C#: `LodInstance.Hysteresis`). `fade_band` 0 is
    /// [`Scene::create_lod_model`] (hard switches with a band of `hysteresis` metres). A fading
    /// level is drawn one instance at a time with a dither variant (only while it fades).
    pub fn create_lod_model_faded(&mut self, levels: &[LodLevel], hysteresis: f32, fade_band: f32) -> Result<ModelId, GraphicsError> {
        self.models.create_lod_model(levels, hysteresis, fade_band)
    }

    /// What a level-of-detail instance drew in the last frame (C#: `LodInstance.State`); a plain
    /// model's instance reports `Whole(0)` while drawn. None for an unknown instance.
    pub fn lod_state(&self, id: InstanceId) -> Option<crate::LodState> {
        self.models.slots.get(id).map(|s| s.lod_state)
    }

    /// What a model is (None while it loads, or for an unknown id).
    pub fn model_info(&self, model: ModelId) -> Option<&ModelInfo> {
        self.models.model_info(model)
    }

    /// The clip number of a model's animation by name.
    pub fn find_animation(&self, model: ModelId, name: &str) -> Option<usize> {
        self.models.model_info(model)?.animations.iter().position(|a| a.name.as_deref() == Some(name))
    }

    /// Sets a model's own draw distance in metres (None: only
    /// [`QualitySettings::draw_distance`] applies): instances farther than the nearer of the two
    /// are not drawn. Put it inside the fog so that small things fade rather than pop.
    pub fn set_model_draw_distance(&mut self, model: ModelId, distance: Option<f32>) {
        match distance {
            Some(d) => {
                self.models.draw_distances.insert(model, d);
            }
            None => {
                self.models.draw_distances.remove(&model);
            }
        }
    }

    /// Frees a model's GPU data; its instances are destroyed with it; level-of-detail models
    /// using it stop drawing. False for an unknown id.
    pub fn remove_model(&mut self, model: ModelId) -> bool {
        self.models.remove_model(model)
    }

    // -------------------------------------------------------------------- model instances

    /// Places an instance of a model (it may still be loading) at `world`; it is drawn from
    /// creation until destroyed, while visible.
    pub fn create_instance(&mut self, model: ModelId, world: Mat4) -> InstanceId {
        self.models.create_instance(model, world)
    }

    /// Removes an instance. False for an unknown id.
    pub fn destroy_instance(&mut self, id: InstanceId) -> bool {
        self.models.slots.remove(id).is_some()
    }

    /// Moves an instance (model to world). False for an unknown id.
    pub fn set_instance_world(&mut self, id: InstanceId, world: Mat4) -> bool {
        self.models.slots.get_mut(id).map(|s| s.transform = world).is_some()
    }

    /// An instance's model-to-world transform.
    pub fn instance_world(&self, id: InstanceId) -> Option<Mat4> {
        self.models.slots.get(id).map(|s| s.transform)
    }

    /// Shows or hides an instance (a hidden one costs nothing to draw; its clips still run).
    pub fn set_instance_visible(&mut self, id: InstanceId, visible: bool) -> bool {
        self.models.slots.get_mut(id).map(|s| s.visible = visible).is_some()
    }

    /// Sets an instance's tint (rgb times the base colour; alpha below 1 draws it blended) and
    /// highlight (light it gives off).
    pub fn set_instance_look(&mut self, id: InstanceId, look: InstanceLook) -> bool {
        self.models.slots.get_mut(id).map(|s| s.look = look).is_some()
    }

    /// Multiplies the emission of an instance's materials (C#: `ModelInstance.EmissiveStrength`;
    /// 1: as the materials say, 0: no emission). False for an unknown instance.
    pub fn set_instance_emissive_strength(&mut self, id: InstanceId, strength: f32) -> bool {
        self.models.slots.get_mut(id).map(|s| s.emissive_strength = if strength.is_finite() { strength.max(0.0) } else { 1.0 }).is_some()
    }

    /// Whether an instance is never culled against the eyes' views (C#: `NeverCull`; for things
    /// whose bounds do not hold everything they show). The draw distance still applies.
    pub fn set_instance_never_cull(&mut self, id: InstanceId, never_cull: bool) -> bool {
        self.models.slots.get_mut(id).map(|s| s.never_cull = never_cull).is_some()
    }

    /// Whether an instance casts shadows and whether shadows fall on it (C#: `CastsShadows`,
    /// `ReceivesShadows`; both true by default; they matter only while shadows are on).
    pub fn set_instance_shadows(&mut self, id: InstanceId, casts: bool, receives: bool) -> bool {
        self.models
            .slots
            .get_mut(id)
            .map(|s| {
                s.casts_shadows = casts;
                s.receives_shadows = receives;
            })
            .is_some()
    }

    /// Sets morph weights of node `node`'s mesh on an instance from target `first` on (C#:
    /// `ModelInstance.SetMorphWeight(s)`): from then on they REPLACE what the clips and the
    /// defaults give that node, every frame, until [`Scene::clear_morph_weights`]. Weights past
    /// the mesh's targets are ignored; targets not written keep the node's defaults. False for an
    /// unknown instance, a model not ready, or a node without a morphed mesh.
    pub fn set_morph_weights(&mut self, id: InstanceId, node: usize, first: usize, weights: &[f32]) -> bool {
        let Some(model) = self.models.slots.get(id).and_then(|s| self.models.pose_model(s.model)) else {
            return false;
        };
        let Some(info) = self.models.morph_defaults(model, node) else {
            return false;
        };
        let slot = self.models.slots.get_mut(id).expect("checked");
        let entry = match slot.morph_overrides.iter_mut().position(|(n, _)| *n == node) {
            Some(i) => &mut slot.morph_overrides[i].1,
            None => {
                slot.morph_overrides.push((node, info));
                &mut slot.morph_overrides.last_mut().expect("pushed").1
            }
        };
        for (k, w) in weights.iter().enumerate() {
            if let Some(target) = entry.get_mut(first + k) {
                *target = if w.is_finite() { *w } else { 0.0 };
            }
        }
        true
    }

    /// Clears the morph-weight overrides of node `node` (None: every node) of an instance: the
    /// clips and the defaults decide again.
    pub fn clear_morph_weights(&mut self, id: InstanceId, node: Option<usize>) -> bool {
        self.models
            .slots
            .get_mut(id)
            .map(|s| match node {
                Some(n) => s.morph_overrides.retain(|(k, _)| *k != n),
                None => s.morph_overrides.clear(),
            })
            .is_some()
    }

    /// Shows or hides node `node` of an instance: a hidden node's parts are not drawn, nor those
    /// of its descendants; its pose is still computed (C#: `SetNodeVisible`). Nodes are the
    /// model's (the first level's for a level-of-detail model; other levels are drawn whole).
    /// False for an unknown instance or node.
    pub fn set_node_visible(&mut self, id: InstanceId, node: usize, visible: bool) -> bool {
        self.models.set_node_visible(id, node, visible)
    }

    /// Shows every node of an instance again (C#: `ShowAllNodes`).
    pub fn show_all_nodes(&mut self, id: InstanceId) -> bool {
        self.models.slots.get_mut(id).map(|s| s.hidden_nodes.clear()).is_some()
    }

    /// True unless the application hid node `node` of the instance (its own flag, not its
    /// ancestors').
    pub fn is_node_visible(&self, id: InstanceId, node: usize) -> bool {
        self.models.slots.get(id).is_some_and(|s| !s.hidden_nodes.get(node).copied().unwrap_or(false))
    }

    /// Sets a POSE OVERRIDE: node `node`'s local transform is `local` every frame, replacing what
    /// the clips give it, until cleared with [`Scene::clear_pose_override`] (C#:
    /// `SetLocalTransform` and a pose edit, whose writes would last one frame with native
    /// animation). Nodes are the model's (the first level's for a level-of-detail model).
    pub fn set_pose_override(&mut self, id: InstanceId, node: usize, local: NodeTransform) -> bool {
        self.models.set_pose_override(id, node, Some(local))
    }

    /// Clears node `node`'s pose override (C#: `ClearPoseOverride`).
    pub fn clear_pose_override(&mut self, id: InstanceId, node: usize) -> bool {
        self.models.set_pose_override(id, node, None)
    }

    /// Clears every pose override of an instance (C#: `ResetPose`).
    pub fn clear_pose_overrides(&mut self, id: InstanceId) -> bool {
        self.models.slots.get_mut(id).map(|s| s.overrides.clear()).is_some()
    }

    /// The local transforms an instance's player wrote last (the rest pose when it has no
    /// player); pose overrides are not included.
    pub fn local_transforms(&self, id: InstanceId) -> Option<Vec<NodeTransform>> {
        let slot = self.models.slots.get(id)?;
        match &slot.player {
            Some(p) => Some(p.locals.clone()),
            None => {
                let model = self.models.pose_model(slot.model)?;
                Some(self.models.models.get(model).and_then(|m| match m {
                    crate::render::models::ModelEntry::Mesh(g, _) => Some(g.data.nodes.iter().map(|n| n.default_transform).collect()),
                    _ => None,
                })?)
            }
        }
    }

    /// Changes the texture-coordinate transform of one texture slot of one material of a model
    /// (C#: `Model.SetMaterialTextureTransform(material, kind, Matrix3x2)`; `transform` in
    /// Matrix3x2 order M11, M12, M21, M22, M31, M32), for every instance; the material draws
    /// with per-slot transforms from then on (the default material is the last index).
    pub fn set_material_texture_transform(&mut self, model: ModelId, material: usize, kind: ModelTextureKind, transform: [f32; 6]) -> bool {
        self.models.set_material_texture_transform(model, material, kind, transform)
    }

    /// Puts a scene texture (an ordinary, animated or sprite-canvas texture) into slot `kind` of
    /// material `material` of a model, for every instance (C#: `Model.SetMaterialTexture`); None
    /// puts the model's own texture back. The texture should be sRGB for colour slots (base
    /// colour, emissive) and linear for data slots. A normal map or an occlusion texture put into
    /// an empty slot switches that shading on. False for an unknown model (or one still loading),
    /// material or texture.
    pub fn set_material_texture(&mut self, model: ModelId, material: usize, kind: ModelTextureKind, texture: Option<TextureId>) -> bool {
        let gpu = match texture {
            Some(t) => match self.textures.get(t) {
                Some(entry) => Some(entry.gpu.clone()),
                None => return false,
            },
            None => None,
        };
        self.models.set_material_texture(model, material, kind, gpu)
    }

    /// The nearest thing a ray hits: model instances by their culling bounds (the bounds over
    /// every pose) and mesh instances by their mesh's bounds, both moved by their world
    /// transforms; only visible ones. `direction` need not be unit length; hits from 0 to
    /// `max_distance` metres along the unit ray count. Bounds, not triangles: a ray through an
    /// empty corner of a tree's box hits the tree.
    pub fn ray_cast(&self, origin: Vec3, direction: Vec3, max_distance: f32) -> Option<RayHit> {
        let dir = direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let mut best: Option<RayHit> = None;
        let mut consider = |hit: Option<f32>, target: RayTarget| {
            if let Some(d) = hit
                && d <= max_distance
                && best.is_none_or(|b| d < b.distance)
            {
                best = Some(RayHit { target, distance: d, point: origin + dir * d });
            }
        };
        for (id, slot) in self.models.slots.iter() {
            if slot.visible
                && let Some(bounds) = self.models.instance_bounds(id)
            {
                consider(ray_box(origin, dir, &bounds), RayTarget::Instance(id));
            }
        }
        for (id, instance) in self.meshes.instances.iter() {
            if instance.visible
                && let Some(mesh) = self.meshes.meshes.get(instance.mesh)
            {
                consider(ray_box(origin, dir, &mesh.bounds.transformed(&instance.world)), RayTarget::MeshInstance(id));
            }
        }
        best
    }

    /// The world-space bounds an instance is culled with (its model's bounds over every pose).
    pub fn instance_bounds(&self, id: InstanceId) -> Option<Aabb> {
        self.models.instance_bounds(id)
    }

    /// The world matrix of node `node` of an instance in the pose drawn last frame (the rest
    /// pose before its first animated frame, and while it is beyond the animation distance).
    pub fn node_world_matrix(&self, id: InstanceId, node: usize) -> Option<Mat4> {
        self.models.node_transform(id, node)
    }

    /// The number of live model instances.
    pub fn instance_count(&self) -> usize {
        self.models.slots.len()
    }

    // -------------------------------------------------------------------------- animation

    /// The animation player of an instance (made on first use), to play, cross-fade, blend and
    /// stop clips; it is advanced by the scene time in every [`Scene::prepare`]. None for an
    /// unknown instance or one whose model is not ready yet.
    pub fn animation(&mut self, id: InstanceId) -> Option<AnimationPlayer<'_>> {
        self.models.animation(id)
    }

    /// The playing states of an instance's player as of the last frame (empty when it has
    /// none).
    pub fn animation_snapshot(&self, id: InstanceId) -> Vec<AnimationStateSnapshot> {
        let Some(player) = self.models.slots.get(id).and_then(|s| s.player.as_ref()) else {
            return Vec::new();
        };
        player
            .data
            .states_iter()
            .map(|s| AnimationStateSnapshot { id: s.id(), clip: s.clip_index(), time: s.time(), normalized_time: s.normalized_time(), weight: s.weight(), is_fading: s.is_fading(), loop_count: s.loop_count(), is_finished: s.is_finished(), loop_mode: s.loop_mode, layer: s.layer() })
            .collect()
    }

    // ------------------------------------------------------------------------ environment

    /// Sets the sun and the ambient light.
    pub fn set_lighting(&mut self, lighting: Lighting) {
        self.models.lighting = lighting;
    }

    /// The lighting in use.
    pub fn lighting(&self) -> Lighting {
        self.models.lighting
    }

    /// Sets the local lights (point lights and spotlights) that light models and the ground.
    /// Up to [`crate::MAX_LOCAL_LIGHTS`] are shaded each frame: the ones that matter most from
    /// the point between the eyes (brightest over squared distance) among those whose reach gets
    /// into either eye's view. An empty list costs nothing (no light pipelines exist then).
    pub fn set_local_lights(&mut self, lights: &[crate::LocalLight]) {
        self.models.local_lights = lights.to_vec();
    }

    /// Sets the directional lights besides the sun (C#: `SceneLighting.AdditionalLights`, at most
    /// seven are sent): each takes one of the [`crate::MAX_LOCAL_LIGHTS`] places of the local
    /// lights (before them) and is shaded on models, the ground and lit meshes; none casts a
    /// shadow. An empty list costs nothing.
    pub fn set_directional_lights(&mut self, lights: &[crate::DirectionalLight]) {
        self.models.directional_lights = lights.iter().copied().filter(|l| l.direction.is_finite() && l.direction.length_squared() > 0.0 && l.color.is_finite()).collect();
    }

    /// Sets the shadows (the sun's cascades fitted to both eyes, spotlights with
    /// `casts_shadows`); off by default, and nothing of them runs while off.
    pub fn set_shadows(&mut self, shadows: crate::ShadowSettings) {
        self.models.shadow_settings = shadows;
    }

    /// Records this frame's shadow passes into `encoder` before the eye passes, with
    /// `timestamps`' beginning index written at the start of the first one (for timing the whole
    /// frame from there). [`Scene::render_eye`] does it by itself for the left eye when it has not
    /// been done; call it yourself only to time it or to use [`Scene::draw_eye`] in passes of
    /// your own. False when there was nothing to record (no shadows, or already recorded).
    ///
    /// It also records the frame's other work that must come before the eye passes and does not
    /// depend on the eye (particle steps); a caller that draws with [`Scene::draw_eye`] MUST call
    /// it once per frame before its eye passes. It also copies the frames animated textures show
    /// and draws the sprite canvases whose lists changed.
    /// True when a pass was recorded (and then `timestamps`' beginning index was written at the
    /// start of the first).
    pub fn render_shadows(&mut self, encoder: &mut wgpu::CommandEncoder, timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) -> bool {
        let mut timestamps = timestamps;
        let mut recorded = false;
        if !self.frame_work_recorded {
            self.frame_work_recorded = true;
            let mut changed = Vec::new();
            for (id, animation) in &mut self.animated {
                if animation.has_work()
                    && let Some(entry) = self.textures.get(*id)
                {
                    animation.record(encoder, &entry.gpu.texture);
                    changed.push(*id);
                }
            }
            if let Some(canvases) = self.canvases.as_mut().filter(|c| c.has_work(&changed)) {
                canvases.record(encoder, &changed, timestamps.take());
                recorded = true;
            }
            if let Some(water) = self.water.as_mut().filter(|w| w.has_work()) {
                let compute = timestamps.take().map(|t| wgpu::ComputePassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: t.beginning_of_pass_write_index, end_of_pass_write_index: None });
                water.record(encoder, compute);
                recorded = true;
            }
            if let Some(particles) = self.particles.as_mut().filter(|p| p.has_work()) {
                let compute = timestamps.take().map(|t| wgpu::ComputePassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: t.beginning_of_pass_write_index, end_of_pass_write_index: None });
                particles.record(encoder, compute);
                recorded = true;
            }
        }
        let meshes = &self.meshes;
        let shadows = self.models.render_shadows(encoder, timestamps, |pass, layer| meshes.draw_shadow(pass, layer));
        recorded || shadows
    }

    /// Sets the fog (and the horizon colour).
    pub fn set_fog(&mut self, fog: Fog) {
        self.models.fog = fog;
    }

    /// Sets the sky.
    pub fn set_sky(&mut self, sky: SkySettings) {
        self.models.sky = sky;
    }

    /// Sets the tone curve of models, the ground and the sky.
    pub fn set_tone_mapping(&mut self, operator: ToneMapOperator) {
        self.models.tone = operator;
    }

    // ------------------------------------------------------------------------ environments

    fn baker(&mut self) -> &mut EnvironmentBaker {
        let gpu = &self.gpu;
        self.baker.get_or_insert_with(|| EnvironmentBaker::new(gpu.device(), gpu.queue()))
    }

    /// An environment baked from a linear panorama (equirectangular; C#:
    /// `GraphicsContext.CreateEnvironment`, the C# side decoding `.hdr` files into the
    /// [`FloatImage`]). Baked on the GPU now (the work is queued; it takes some milliseconds per
    /// face at the default sizes).
    pub fn create_environment(&mut self, panorama: &FloatImage, options: Option<&EnvironmentOptions>) -> EnvironmentId {
        let options = options.copied().unwrap_or_default();
        let environment = self.baker().from_panorama(panorama, &options);
        self.environments.insert(environment)
    }

    /// An environment baked from the analytic sky (C#: `GraphicsContext.CreateProceduralSky`).
    pub fn create_procedural_sky(&mut self, sky: &ProceduralSkyOptions, options: Option<&EnvironmentOptions>) -> EnvironmentId {
        let options = options.copied().unwrap_or_default();
        let environment = self.baker().from_sky(sky, &options);
        self.environments.insert(environment)
    }

    /// What an environment is (None: no such environment).
    pub fn environment_info(&self, id: EnvironmentId) -> Option<EnvironmentInfo> {
        self.environments.get(id).map(|e| e.info)
    }

    /// Destroys an environment; the image light and the skybox stop using it.
    pub fn destroy_environment(&mut self, id: EnvironmentId) -> bool {
        if self.image_lighting.is_some_and(|l| l.environment == id) {
            self.set_image_lighting(None);
        }
        if self.skybox.is_some_and(|s| s.environment == id) {
            self.set_skybox(None);
        }
        self.environments.remove(id).is_some()
    }

    /// Lights models and the ground from an environment (image-based light: diffuse irradiance
    /// and prefiltered reflections), or from the lighting's ambient colours again (None). False
    /// (and nothing changes) for an unknown environment. The image light costs nothing while
    /// off (no pipeline samples it).
    pub fn set_image_lighting(&mut self, lighting: Option<ImageLighting>) -> bool {
        let on = match lighting {
            Some(l) => {
                let Some(environment) = self.environments.get(l.environment) else {
                    return false;
                };
                let (irradiance, prefiltered, levels) = (environment.irradiance.clone(), environment.prefiltered.clone(), environment.info.prefiltered_mip_levels);
                let lut = self.baker().brdf_lut();
                let sampler = self.baker().sampler().clone();
                let image = &mut self.models.image;
                image.irradiance = irradiance;
                image.prefiltered = prefiltered;
                image.lut = lut;
                image.sampler = sampler;
                Some((l.intensity.max(0.0), l.rotation, (levels - 1) as f32))
            }
            None => None,
        };
        self.models.image.on = on;
        self.image_lighting = lighting;
        self.models.rebuild_frame_groups();
        true
    }

    /// The image light set (None: the ambient colours light).
    pub fn image_lighting(&self) -> Option<ImageLighting> {
        self.image_lighting
    }

    /// Shows an environment behind everything instead of the gradient sky (C#: `Scene.Sky` with
    /// the Environment mode), or the [`SkySettings`] sky again (None). False for an unknown
    /// environment.
    pub fn set_skybox(&mut self, skybox: Option<Skybox>) -> bool {
        match skybox {
            Some(s) => {
                let Some(environment) = self.environments.get(s.environment) else {
                    return false;
                };
                let blur = s.blur.clamp(0.0, 1.0);
                let params = [s.intensity.max(0.0), s.rotation, if blur > 0.0 { 1.0 } else { 0.0 }, 0.0, 0.0, blur * (environment.info.prefiltered_mip_levels - 1) as f32, 0.0, 0.0];
                let device = self.gpu.device();
                let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics skybox"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.gpu.queue().write_buffer(&buffer, 0, bytemuck::cast_slice(&params));
                let (radiance, prefiltered) = (environment.radiance.clone(), environment.prefiltered.clone());
                let sampler = self.baker().sampler().clone();
                let group = self.gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("codebrix-hmd-graphics skybox"),
                    layout: &self.models.pipelines.skybox_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&radiance) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&prefiltered) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                    ],
                });
                self.models.skybox = Some(SkyboxGpu { group });
            }
            None => self.models.skybox = None,
        }
        self.skybox = skybox;
        true
    }

    /// The skybox shown (None: the gradient sky or none, as [`SkySettings`] says).
    pub fn skybox(&self) -> Option<Skybox> {
        self.skybox
    }

    /// The bytes of every environment's cubes on the GPU.
    pub fn environment_memory_bytes(&self) -> u64 {
        self.environments.iter().map(|(_, e)| e.bytes).sum()
    }

    // ------------------------------------------------------------------------- glow layers

    /// A glow layer (C#: `GraphicsContext.CreateGlowLayer` + `Scene.Add`): empty, visible,
    /// additive, no near fade. Its glows are drawn in both eyes after the blended parts, tested
    /// against depth, never writing it.
    pub fn create_glow_layer(&mut self) -> GlowLayerId {
        let (gpu, options) = (&self.gpu, &self.options);
        let white = self.models.builder.white_srgb.view.clone();
        self.glows.get_or_insert_with(|| GlowRenderer::new(gpu.device(), gpu.queue(), options.color_format, options.depth_format, options.sample_count, &white)).create()
    }

    /// Replaces a layer's glows (C#: `GlowLayer.Begin`, `Add`/`AddOriented`/`AddAll`, `End`):
    /// the list is drawn every frame until replaced. False for an unknown layer.
    pub fn set_glows(&mut self, layer: GlowLayerId, glows: &[(Glow, GlowFacing)]) -> bool {
        self.glows.as_mut().is_some_and(|g| g.set_glows(layer, glows))
    }

    /// Sets a layer's near fade, blending and visibility.
    pub fn set_glow_layer_options(&mut self, layer: GlowLayerId, options: GlowLayerOptions) -> bool {
        self.glows.as_mut().is_some_and(|g| g.set_options(layer, options))
    }

    /// Destroys a glow layer.
    pub fn destroy_glow_layer(&mut self, layer: GlowLayerId) -> bool {
        self.glows.as_mut().is_some_and(|g| g.destroy(layer))
    }

    // --------------------------------------------------------------------------------- water

    fn water(&mut self) -> &mut crate::water::WaterRenderer {
        let (gpu, options) = (&self.gpu, &self.options);
        self.water.get_or_insert_with(|| crate::water::WaterRenderer::new(gpu.device(), gpu.queue(), options.depth_format, options.sample_count))
    }

    fn wave_field(&mut self, id: crate::WaveFieldId) -> Option<&mut crate::water::WaveField> {
        self.water.as_mut()?.fields.get_mut(id)
    }

    /// A WAVE FIELD (C#: `GraphicsContext.CreateWaveField`): a grid of water heights simulated
    /// on the GPU by fixed-rate steps that follow the scene time (recorded with the frame's work
    /// before the eye passes), disturbed by drops, wakes, rain and stirring; a water surface
    /// shows it through [`crate::WaterField::of`]. Err for options out of range (the message
    /// says which, and what holds). Nothing of water exists until the first field, mask or
    /// surface.
    pub fn create_wave_field(&mut self, options: &crate::WaveFieldOptions) -> Result<crate::WaveFieldId, GraphicsError> {
        self.water().create_field(options)
    }

    /// Destroys a wave field (surfaces that show it go flat).
    pub fn destroy_wave_field(&mut self, id: crate::WaveFieldId) -> bool {
        self.water.as_mut().is_some_and(|w| w.fields.remove(id).is_some())
    }

    /// What a wave field is and has done (C#: `SimulatedTime`, `StepsTaken`, `LastStepCount`).
    pub fn wave_field_info(&self, id: crate::WaveFieldId) -> Option<crate::WaveFieldInfo> {
        self.water.as_ref()?.fields.get(id).map(|f| f.info())
    }

    /// Drops a disturbance into a wave field at its next step (C#: `Drop`).
    pub fn wave_field_drop(&mut self, id: crate::WaveFieldId, drop: crate::WaveDrop) -> bool {
        self.wave_field(id).map(|f| f.drop(drop)).is_some()
    }

    /// Sets (or with None ends) wake `slot` of a wave field: a moving thing pressing a trough
    /// along its path (C#: `SetWake`). Err for a slot past [`crate::MAX_WAVE_WAKES`] or an unknown
    /// field.
    pub fn set_wave_field_wake(&mut self, id: crate::WaveFieldId, slot: usize, wake: Option<crate::WaveWake>) -> Result<(), GraphicsError> {
        self.wave_field(id).ok_or_else(|| GraphicsError::new("No such wave field."))?.set_wake(slot, wake)
    }

    /// Sets (or with None stops) a wave field's rain (C#: `SetRain`).
    pub fn set_wave_field_rain(&mut self, id: crate::WaveFieldId, rain: Option<crate::WaveRain>) -> bool {
        self.wave_field(id).map(|f| f.set_rain(rain)).is_some()
    }

    /// Presses a stirring pointer into a wave field at a field point (None: off the field) (C#:
    /// `StirPress`; a controller's ray through [`crate::WaterSurface::field_point`]).
    pub fn wave_field_stir_press(&mut self, id: crate::WaveFieldId, pointer: u32, point: Option<Vec2>, stir: &crate::WaveStir) -> bool {
        self.wave_field(id).map(|f| f.stir_press(pointer, point, stir)).is_some()
    }

    /// Moves a pressed stirring pointer (C#: `StirMove`).
    pub fn wave_field_stir_move(&mut self, id: crate::WaveFieldId, pointer: u32, point: Option<Vec2>, stir: &crate::WaveStir) -> bool {
        self.wave_field(id).map(|f| f.stir_move(pointer, point, stir)).is_some()
    }

    /// Releases a stirring pointer (C#: `StirRelease`).
    pub fn wave_field_stir_release(&mut self, id: crate::WaveFieldId, pointer: u32) -> bool {
        self.wave_field(id).map(|f| f.stir_release(pointer)).is_some()
    }

    /// Sets a wave field's wave speed (C#: `SetWaveSpeed`); Err when too fast for its step rate.
    pub fn set_wave_field_speed(&mut self, id: crate::WaveFieldId, units_per_second: f32) -> Result<(), GraphicsError> {
        self.wave_field(id).ok_or_else(|| GraphicsError::new("No such wave field."))?.set_wave_speed(units_per_second)
    }

    /// Sets a wave field's damping, the share of a wave kept per second (C#: `SetDamping`).
    pub fn set_wave_field_damping(&mut self, id: crate::WaveFieldId, kept_per_second: f32) -> Result<(), GraphicsError> {
        self.wave_field(id).ok_or_else(|| GraphicsError::new("No such wave field."))?.set_damping(kept_per_second)
    }

    /// Sets how a wave field's edges treat waves (C#: `SetEdge`).
    pub fn set_wave_field_edge(&mut self, id: crate::WaveFieldId, edge: crate::WaveEdge) -> bool {
        self.wave_field(id).map(|f| f.set_edge(edge)).is_some()
    }

    /// Sets (or with None clears) where a wave field holds water (C#: `SetMask`).
    pub fn set_wave_field_mask(&mut self, id: crate::WaveFieldId, mask: Option<&crate::WaveMask>) -> Result<(), GraphicsError> {
        self.wave_field(id).ok_or_else(|| GraphicsError::new("No such wave field."))?.set_mask(mask)
    }

    /// Calms a wave field (C#: `Reset()`); cleared in the next frame.
    pub fn reset_wave_field(&mut self, id: crate::WaveFieldId) -> bool {
        self.wave_field(id).map(|f| f.reset()).is_some()
    }

    /// The GPU picture of a coverage (C#: `GraphicsContext.CreateWaterMask`), named by a
    /// [`crate::WaterMask`] to shape a surface.
    pub fn create_water_mask(&mut self, coverage: &crate::WaterCoverage) -> Result<crate::WaterMaskId, GraphicsError> {
        let (device, queue) = (self.gpu.device().clone(), self.gpu.queue().clone());
        let texture = crate::water::water_mask_texture(&device, &queue, coverage, None)?;
        Ok(self.water().masks.insert(Arc::new(texture)))
    }

    /// Destroys a water mask (surfaces that name it are drawn unshaped).
    pub fn destroy_water_mask(&mut self, id: crate::WaterMaskId) -> bool {
        self.water.as_mut().is_some_and(|w| w.masks.remove(id).is_some())
    }

    /// Adds a WATER SURFACE (C#: `Scene.Add(surface)`): drawn in both eyes from the next frame,
    /// each eye reading its own capture of the scene behind it (two captures a frame; the frame
    /// is drawn in two passes per eye, see the module `water::renderer`). Change it with
    /// [`Scene::set_water_surface`] (C#: `surface.Commit()`).
    pub fn create_water_surface(&mut self, surface: &crate::WaterSurface) -> crate::WaterSurfaceId {
        self.water().surfaces.insert(surface.clone())
    }

    /// Why this scene cannot draw water (None: it can): its capture reads a Depth32Float depth
    /// of 1 or 4 samples ([`SceneOptions`]); with other options surfaces are kept but not drawn.
    pub fn water_refusal(&self) -> Option<String> {
        match &self.water {
            Some(w) => w.refusal().map(|e| e.to_string()),
            None => crate::water::capture_plan(self.options.sample_count, Some(self.options.depth_format)).err().map(|e| e.to_string()),
        }
    }

    /// Replaces a surface's description. False for an unknown surface.
    pub fn set_water_surface(&mut self, id: crate::WaterSurfaceId, surface: &crate::WaterSurface) -> bool {
        self.water.as_mut().and_then(|w| w.surfaces.get_mut(id)).map(|s| *s = surface.clone()).is_some()
    }

    /// A surface's description.
    pub fn water_surface(&self, id: crate::WaterSurfaceId) -> Option<crate::WaterSurface> {
        self.water.as_ref()?.surfaces.get(id).cloned()
    }

    /// Removes a water surface (the last one gone, the eyes are drawn in one pass each again).
    pub fn destroy_water_surface(&mut self, id: crate::WaterSurfaceId) -> bool {
        self.water.as_mut().is_some_and(|w| w.surfaces.remove(id).is_some())
    }

    /// The environment the water REFLECTS whatever lights the scene (C#:
    /// `Scene.WaterReflectionEnvironment`): its prefiltered cube at the look's roughness, scaled by
    /// `intensity` and turned by `rotation`; None: the image light's environment, or the ambient
    /// hemisphere. False (nothing changes) for an unknown environment.
    pub fn set_water_reflection_environment(&mut self, reflection: Option<ImageLighting>) -> bool {
        let value = match reflection {
            Some(r) => {
                let Some(environment) = self.environments.get(r.environment) else {
                    return false;
                };
                Some((environment.prefiltered.clone(), r.intensity.max(0.0), r.rotation, (environment.info.prefiltered_mip_levels - 1) as f32))
            }
            None => None,
        };
        self.water().reflection = value;
        true
    }

    // ----------------------------------------------------------------------- sprite canvases

    /// A SPRITE CANVAS (C#: the panel a `SpriteBatch` draws into): a texture of
    /// `options.width` x `options.height` pixels, cleared to `options.clear`, that a
    /// [`SpriteList`] is drawn into on the GPU ([`Scene::set_sprites`]) - once when the list
    /// changes or an animated texture in it shows a new frame, never per eye. Its picture is an
    /// ordinary scene texture ([`Scene::sprite_canvas_texture`]): put it on a material, a ground,
    /// a particle system, or (through [`Scene::texture_view`]) on a panel. Nothing of sprites
    /// exists until the first canvas.
    pub fn create_sprite_canvas(&mut self, options: &SpriteCanvasOptions) -> Result<SpriteCanvasId, GraphicsError> {
        let (gpu, white) = (&self.gpu, self.models.builder.white_srgb.clone());
        let canvases = self.canvases.get_or_insert_with(|| SpriteCanvases::new(gpu.device(), gpu.queue(), white));
        let (texture, msaa) = canvases.make_texture(options)?;
        let texture = Arc::new(texture);
        let texture_options = TextureOptions { srgb: options.srgb, mipmaps: false, alpha_cutoff: None, label: options.label.clone() };
        let id = self.textures.insert(TextureEntry::from_gpu(texture.clone(), options.width, options.height, texture_options));
        Ok(self.canvases.as_mut().expect("made above").adopt(id, texture, msaa, options))
    }

    /// The scene texture that shows a canvas's picture.
    pub fn sprite_canvas_texture(&self, id: SpriteCanvasId) -> Option<TextureId> {
        self.canvases.as_ref()?.texture(id)
    }

    /// A canvas's size in pixels.
    pub fn sprite_canvas_size(&self, id: SpriteCanvasId) -> Option<(u32, u32)> {
        self.canvases.as_ref()?.size(id)
    }

    /// Replaces what a canvas shows (C#: `SpriteBatch.End()` sending the list): drawn into it
    /// in the next frame, before the eye passes. Err for an unknown canvas or a texture of the
    /// list that does not exist (the canvas keeps its old list then).
    pub fn set_sprites(&mut self, id: SpriteCanvasId, list: &SpriteList) -> Result<(), GraphicsError> {
        let Some(canvases) = self.canvases.as_mut() else {
            return Err(GraphicsError::new("No such sprite canvas."));
        };
        let (textures, animated) = (&self.textures, &self.animated);
        canvases.set(id, list, |t| textures.get(t).map(|e| (e.gpu.clone(), Vec2::new(e.width as f32, e.height as f32), animated.contains_key(&t))))
    }

    /// Changes a canvas's clear colour (drawn again in the next frame).
    pub fn set_sprite_canvas_clear(&mut self, id: SpriteCanvasId, clear: crate::Color4) -> bool {
        self.canvases.as_mut().is_some_and(|c| c.set_clear(id, clear))
    }

    /// Destroys a canvas and its texture (materials that show it keep the last picture).
    pub fn destroy_sprite_canvas(&mut self, id: SpriteCanvasId) -> bool {
        match self.canvases.as_mut().and_then(|c| c.destroy(id)) {
            Some(texture) => {
                self.textures.remove(texture);
                true
            }
            None => false,
        }
    }

    /// The GPU view of a scene texture (a sprite canvas's, an animated texture's, any), for a
    /// renderer outside the scene that shows it - the runtime's panels. The view stays valid while
    /// the caller holds it, even after the texture is destroyed.
    pub fn texture_view(&self, id: TextureId) -> Option<wgpu::TextureView> {
        self.textures.get(id).map(|t| t.gpu.view.clone())
    }

    // ---------------------------------------------------------------------- particle systems

    /// A particle system (C#: `GraphicsContext.CreateParticleSystem` + `Scene.Add`) with the
    /// default emitter and settings: simulated on the GPU once per frame by the scene time's
    /// advance (a compute step recorded before the eye passes), drawn in both eyes after the glow
    /// layers - camera-facing soft sprites (facing each eye), additive or transparent (not
    /// sorted), depth-tested, never writing depth. Nothing of particles exists until the first
    /// system. Err for a capacity outside 1 to [`crate::MAX_PARTICLE_CAPACITY`].
    pub fn create_particle_system(&mut self, options: &ParticleSystemOptions) -> Result<ParticleSystemId, GraphicsError> {
        let (gpu, scene_options) = (&self.gpu, &self.options);
        let white = self.models.builder.white_srgb.view.clone();
        self.particles.get_or_insert_with(|| ParticleRenderer::new(gpu.device(), gpu.queue(), scene_options.color_format, scene_options.depth_format, scene_options.sample_count, &white)).create(options)
    }

    /// Destroys a particle system (its particles vanish at once).
    pub fn destroy_particle_system(&mut self, id: ParticleSystemId) -> bool {
        self.particles.as_mut().is_some_and(|p| p.destroy(id))
    }

    /// Emitter `index` of a system (0: the first, which every system has; C#: `Emitter`,
    /// `GetEmitter`).
    pub fn particle_emitter(&self, id: ParticleSystemId, index: usize) -> Option<ParticleEmitter> {
        self.particles.as_ref()?.emitter(id, index)
    }

    /// Replaces emitter `index` of a system (C#: setting `Emitter`, or a changed emitter
    /// committed); it applies from the next frame. A moved emitter's particles start along its
    /// path. False for an unknown system or emitter.
    pub fn set_particle_emitter(&mut self, id: ParticleSystemId, index: usize, emitter: ParticleEmitter) -> bool {
        self.particles.as_mut().is_some_and(|p| p.set_emitter(id, index, emitter))
    }

    /// Adds an emitter and returns its index (C#: `AddEmitter`): it spawns from the next frame,
    /// with the system's settings, capacity and drawing. Err past
    /// [`crate::MAX_PARTICLE_EMITTERS`] or for an unknown system.
    pub fn add_particle_emitter(&mut self, id: ParticleSystemId, emitter: ParticleEmitter) -> Result<usize, GraphicsError> {
        self.particles.as_mut().ok_or_else(|| GraphicsError::new("No such particle system."))?.add_emitter(id, emitter)
    }

    /// Removes emitter `index` (C#: `RemoveEmitter`); later emitters move down one index; its
    /// living particles live out their lives. Err for emitter 0 (it always stays: set its rate to
    /// 0 to quiet it) or past the last.
    pub fn remove_particle_emitter(&mut self, id: ParticleSystemId, index: usize) -> Result<ParticleEmitter, GraphicsError> {
        self.particles.as_mut().ok_or_else(|| GraphicsError::new("No such particle system."))?.remove_emitter(id, index)
    }

    /// Emits `count` particles from emitter `index` at the next step that moves the clock, on top
    /// of its rate (C#: `Burst` for emitter 0, `BurstFrom`). False for an unknown system or
    /// emitter.
    pub fn burst_particles(&mut self, id: ParticleSystemId, index: usize, count: u32) -> bool {
        self.particles.as_mut().is_some_and(|p| p.burst(id, index, count))
    }

    /// Sets a system's forces and look over life (C#: `Settings`), from the next frame.
    pub fn set_particle_settings(&mut self, id: ParticleSystemId, settings: ParticleSettings) -> bool {
        self.particles.as_mut().is_some_and(|p| p.set_settings(id, settings))
    }

    /// A system's forces and look over life.
    pub fn particle_settings(&self, id: ParticleSystemId) -> Option<ParticleSettings> {
        self.particles.as_ref()?.settings(id)
    }

    /// Draws a system's particles stretched along their motion (C#: `Stretch`), or round (None,
    /// the default).
    pub fn set_particle_stretch(&mut self, id: ParticleSystemId, stretch: Option<ParticleStretch>) -> bool {
        self.particles.as_mut().is_some_and(|p| p.set_stretch(id, stretch))
    }

    /// Lights a system's particles by the scene's lighting (C#: `Lit`; smoke and dust): each
    /// particle's colour times the ambient hemisphere plus the sun times a half-Lambert term
    /// (`(n.l / 2 + 1/2)^2`) on a normal facing the eye, times the exposure. Local lights,
    /// shadows and the image light are not applied. Off by default.
    pub fn set_particles_lit(&mut self, id: ParticleSystemId, lit: bool) -> bool {
        self.particles.as_mut().is_some_and(|p| p.set_lit(id, lit))
    }

    /// Shows or hides a system (a hidden system keeps simulating; it is not drawn).
    pub fn set_particle_system_visible(&mut self, id: ParticleSystemId, visible: bool) -> bool {
        self.particles.as_mut().is_some_and(|p| p.set_visible(id, visible))
    }

    /// Gives every particle of a system the shape of a texture (its colour and straight alpha,
    /// times the particle's colour), or the round soft falloff again (None). Err for an unknown
    /// texture; false for an unknown system.
    pub fn set_particle_texture(&mut self, id: ParticleSystemId, texture: Option<TextureId>) -> Result<bool, GraphicsError> {
        let gpu = self.texture(texture)?;
        let Some(particles) = self.particles.as_mut() else {
            return Ok(false);
        };
        Ok(particles.set_texture(id, texture.zip(gpu.as_deref())))
    }

    /// Kills every particle of a system and starts it over as if just made (C#: `Reset()`; the
    /// same seed gives the same particles again; the emitters are kept, their waiting bursts
    /// dropped). The buffers are cleared in the next frame.
    pub fn reset_particle_system(&mut self, id: ParticleSystemId) -> bool {
        self.particles.as_mut().is_some_and(|p| p.reset(id))
    }

    /// What a system has done as of the last frame (C#: `SpawnedCount`, `SimulatedTime`,
    /// `AliveAtMost`).
    pub fn particle_system_info(&self, id: ParticleSystemId) -> Option<ParticleSystemInfo> {
        self.particles.as_ref()?.info(id)
    }

    // ------------------------------------------------------------------------- HDR, bloom

    /// Puts the scene on the HDR path (C#: `ToneMapping.Hdr`): each eye is drawn into a
    /// half-float target in linear light, then mapped by the tone operator into the eye texture.
    /// Off by default (the shaders map as they draw; nothing of the path exists). Bloom puts the
    /// scene on the path by itself.
    pub fn set_hdr(&mut self, hdr: bool) {
        self.hdr = hdr;
        self.models.hdr = self.hdr || self.bloom.is_some();
    }

    /// Bloom on the HDR path (None: off, the default).
    pub fn set_bloom(&mut self, bloom: Option<BloomSettings>) {
        self.bloom = bloom;
        self.models.hdr = self.hdr || self.bloom.is_some();
    }

    /// True while the eyes are drawn on the HDR path.
    pub fn is_hdr(&self) -> bool {
        self.models.hdr
    }

    /// Sets the fade over the whole view.
    pub fn set_fade(&mut self, fade: FadeSettings) {
        self.fade = fade;
    }

    /// The fade set.
    pub fn fade(&self) -> FadeSettings {
        self.fade
    }

    /// A timer for the stages inside the scene's own passes ([`Scene::render_eye`] and
    /// [`Scene::render_eye_then`]: the water's capture, the HDR tone pass and bloom, and what the
    /// caller draws after an eye, as `codebrix_hmd_gpu::pass_timer::stage`), or None. The caller
    /// marks the other boundaries (the work before the eyes, each eye's start) itself.
    pub fn set_pass_timer(&mut self, timer: Option<Arc<codebrix_hmd_gpu::PassTimer>>) {
        self.pass_timer = timer;
    }

    /// Marks the start of `stage` in `encoder` when a pass timer is set.
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: u8) {
        if let Some(t) = &self.pass_timer {
            t.mark(encoder, stage);
        }
    }

    /// Whether the eye passes draw the fade themselves (default true). A caller that draws
    /// things of its own over the scene that the fade must cover too (the session: the
    /// application's panels and the runtime's controllers) turns it off and draws the fade
    /// itself, last. At full strength the scene is still not drawn (its passes clear to the fade
    /// colour).
    pub fn set_fade_drawn(&mut self, drawn: bool) {
        self.fade_drawn = drawn;
    }

    /// Sets the quality settings.
    pub fn set_quality(&mut self, quality: QualitySettings) {
        self.models.quality = quality;
    }

    /// The quality settings in use.
    pub fn quality(&self) -> QualitySettings {
        self.models.quality
    }

    /// Makes a ground and keeps it on the GPU without drawing it (switch to it with
    /// [`Scene::use_ground`], which costs nothing: a level change with no loading).
    pub fn create_ground(&mut self, settings: &GroundSettings) -> Result<GroundId, GraphicsError> {
        let p = &settings.primary;
        let s = settings.secondary.as_ref();
        let textures = [self.texture(p.base_color)?, self.texture(p.normal)?, self.texture(p.arm)?, self.texture(s.and_then(|s| s.base_color))?, self.texture(s.and_then(|s| s.normal))?, self.texture(s.and_then(|s| s.arm))?];
        Ok(self.models.create_ground(settings, textures))
    }

    /// Draws ground `ground` from now on (None: no ground).
    pub fn use_ground(&mut self, ground: Option<GroundId>) {
        self.models.use_ground(ground);
    }

    /// Frees a ground. False for an unknown id.
    pub fn destroy_ground(&mut self, ground: GroundId) -> bool {
        self.models.remove_ground(ground)
    }

    /// Sets eye `eye`'s hidden-area mask: triangles (three points each) in clip space (x, y from
    /// -1 to 1, y up) covering what the lenses never show; drawn first in each eye pass at the
    /// near plane so nothing else is shaded there. Make them with
    /// [`hidden_area_mask`](crate::hidden_area_mask) from the headset's optics; empty removes it.
    pub fn set_eye_mask(&mut self, eye: usize, triangles: &[Vec2]) {
        self.models.set_eye_mask(eye, triangles);
    }

    // ------------------------------------------------------------------------------ frame

    /// Prepares a frame: adds the models the loading thread finished, advances every animation
    /// player to `scene_time` (seconds since the session opened), culls against both eyes,
    /// chooses levels of detail, samples the poses drawn and uploads instance data and both
    /// eyes' uniforms. Call once per frame, before the eye passes.
    pub fn prepare(&mut self, scene_time: f64, eyes: &[EyeCamera; 2]) -> FrameStats {
        let begun = std::time::Instant::now();
        self.poll_loads();
        let polled = std::time::Instant::now();
        // One pass or two for this frame (decided before anything is prepared: the one-pass
        // pipelines and uniform pairs are made only for frames that use them).
        self.multiview_now = self.multiview_wanted();
        self.models.multiview = self.multiview_now;
        self.meshes.multiview = self.multiview_now;
        if let Some(glows) = &mut self.glows {
            glows.multiview = self.multiview_now;
        }
        if let Some(particles) = &mut self.particles {
            particles.multiview = self.multiview_now;
        }
        let water_drawn = self.water.as_ref().is_some_and(|w| w.has_surfaces());
        self.models.keep_shading_numbers = water_drawn;
        let mut stats = self.models.prepare(scene_time, eyes);
        let modelled = std::time::Instant::now();
        if let Some(water) = &mut self.water {
            let image = self.models.image.on.map(|(intensity, rotation, last)| (&self.models.image.prefiltered, intensity, rotation, last));
            let textures = &self.textures;
            let lookup = |id: TextureId| textures.get(id).map(|t| t.gpu.view.clone());
            water.prepare(scene_time, eyes, &self.models.lighting, image, &self.models.lights_numbers, self.models.shadow_numbers.as_deref(), &lookup);
        }
        for (instance, state, clip) in self.models.finished.drain(..) {
            self.events.push(SceneEvent::ClipFinished { instance, state, clip });
        }
        let quality = self.models.quality;
        self.meshes.prepare(eyes, &self.models.lighting, &self.models.fog, quality.frustum_culling, &self.models.shared_shading());
        let meshed = std::time::Instant::now();
        stats.meshes_drawn = self.meshes.drawn;
        if let Some(glows) = &mut self.glows {
            glows.prepare(eyes, scene_time);
            glows.ensure_pipelines(self.models.hdr);
        }
        for (id, animation) in &mut self.animated {
            if let Some(entry) = self.textures.get(*id) {
                animation.prepare(self.gpu.queue(), scene_time, &entry.gpu.texture);
            }
        }
        if let Some(particles) = &mut self.particles {
            particles.prepare(eyes, scene_time, &self.models.lighting);
            particles.ensure_pipelines(self.models.hdr);
        }
        self.frame_work_recorded = false;
        stats.draw_calls_per_eye += self.meshes.draw_calls();
        stats.triangles_per_eye += self.meshes.triangles;
        if self.fade.amount > 0.0 && self.fade_drawn {
            self.ensure_fade();
            if self.multiview_now
                && let Some(f) = self.fade_pass.as_mut()
                && f.multiview.is_none()
            {
                let device = self.gpu.device();
                f.multiview = Some((fade_pipeline(device, &f.layout, &f.module, self.options, self.options.color_format, true), fade_pipeline(device, &f.layout, &f.module, self.options, crate::render::gpu::HDR_FORMAT, true)));
            }
            if let Some(f) = &self.fade_pass {
                let c = self.fade.color;
                self.gpu.queue().write_buffer(&f.uniform, 0, bytemuck::cast_slice(&[c.x, c.y, c.z, self.fade.amount.clamp(0.0, 1.0)]));
            }
        }
        let ms = |a: std::time::Instant, b: std::time::Instant| b.saturating_duration_since(a).as_secs_f32() * 1000.0;
        self.prepare_ms = [ms(begun, polled), ms(polled, modelled), ms(modelled, meshed), ms(meshed, std::time::Instant::now())];
        self.stats = stats;
        stats
    }

    /// The water of the last frame (C#: `WaterRenderStats`): surfaces in the scene, surfaces
    /// drawn, captures of the eyes' pictures (two per frame while water is drawn: one per eye),
    /// and the surfaces' vertices drawn per eye.
    pub fn water_stats(&self) -> crate::WaterStats {
        match &self.water {
            Some(w) => {
                let drawn = w.drawn() as u32;
                let captured = if drawn > 0 && w.has_surfaces() && self.fade.amount < 1.0 { 2 } else { 0 };
                let (capture_width, capture_height) = if captured > 0 { w.capture_size() } else { (0, 0) };
                crate::WaterStats { surfaces: w.surfaces.len() as u32, drawn, captures: captured, vertices: w.drawn_vertices(), capture_width, capture_height, local_lights: if drawn > 0 { w.local_lights() } else { 0 } }
            }
            None => crate::WaterStats::default(),
        }
    }

    /// The last [`Scene::prepare`]'s CPU time by stage, milliseconds: models finished loading,
    /// the models' preparation, the meshes', the rest (diagnostics).
    pub fn prepare_breakdown_ms(&self) -> [f32; 4] {
        self.prepare_ms
    }

    fn ensure_fade(&mut self) {
        if self.fade_pass.is_some() {
            return;
        }
        let device = self.gpu.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics fade"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics fade"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics fade"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics fade"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics fade"), source: wgpu::ShaderSource::Wgsl(FADE_SHADER.into()) });
        let pipeline = fade_pipeline(device, &pipeline_layout, &module, self.options, self.options.color_format, false);
        let pipeline_hdr = fade_pipeline(device, &pipeline_layout, &module, self.options, crate::render::gpu::HDR_FORMAT, false);
        self.fade_pass = Some(FadePass { pipeline, pipeline_hdr, multiview: None, uniform, group, layout: pipeline_layout, module });
    }

    /// Draws eye `eye` (0 left, 1 right) into a render pass the caller began and will end: the
    /// pass must have one colour attachment of [`SceneOptions::color_format`] with
    /// [`SceneOptions::sample_count`] samples and a depth attachment of
    /// [`SceneOptions::depth_format`] cleared to 1.0, and its viewport set to the frame's part of
    /// the eye texture. The caller clears the colour (to [`Scene::clear_color`]). Order: the
    /// hidden-area mask, opaque models and meshes, the ground, the sky, blended models and
    /// meshes, the fade. With the fade at full strength nothing but the fade is drawn.
    ///
    /// WATER is not drawn here (it needs the eye's picture captured between the opaque and the
    /// blended parts: [`Scene::render_eye`] draws it).
    pub fn draw_eye(&mut self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        self.draw_eye_solid(pass, eye);
        self.draw_eye_rest(pass, eye);
    }

    /// The first part of an eye: the mask, opaque models and meshes, the ground, the sky (what
    /// the water's capture sees).
    fn draw_eye_solid(&mut self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        if self.fade.amount < 1.0 {
            self.models.draw_mask(pass, eye);
            self.models.draw_opaque(pass, eye);
            self.meshes.draw_opaque(pass, eye);
            self.models.draw_background(pass, eye);
        }
    }

    /// The rest of an eye after the solid part (and the water): blended models and meshes, glows,
    /// particles, the fade.
    fn draw_eye_rest(&mut self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        if self.fade.amount < 1.0 {
            self.models.draw_blended(pass, eye);
            self.meshes.draw_blended(pass, eye);
            if let Some(glows) = &self.glows {
                glows.draw(pass, eye, self.models.hdr);
            }
            if let Some(particles) = &self.particles {
                particles.draw(pass, eye, self.models.hdr);
            }
        }
        if self.fade_drawn
            && self.fade.amount > 0.0
            && self.fade.amount < 1.0
            && let Some(f) = &self.fade_pass
        {
            let pipeline = match (&f.multiview, eye == BOTH_EYES, self.models.hdr) {
                (Some((_, hdr)), true, true) => hdr,
                (Some((plain, _)), true, false) => plain,
                (_, _, true) => &f.pipeline_hdr,
                _ => &f.pipeline,
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &f.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// The colour an eye image is cleared to before [`Scene::draw_eye`]: the fog colour, or the
    /// fade colour when the fade is complete (linear; the sRGB target encodes it).
    pub fn clear_color(&self) -> wgpu::Color {
        let c: Vec3 = if self.fade.amount >= 1.0 { self.fade.color } else { self.models.fog.color };
        wgpu::Color { r: f64::from(c.x), g: f64::from(c.y), b: f64::from(c.z), a: 1.0 }
    }

    fn ensure_targets(&mut self, size: (u32, u32)) {
        self.ensure_targets_layers(size, 1);
    }

    /// The depth (and multisample) buffers for `layers` eyes (2: a one-pass frame, 2D-array
    /// views of both layers).
    fn ensure_targets_layers(&mut self, size: (u32, u32), layers: u32) {
        // The water's capture samples the depth: only then is it made sampleable (a depth buffer
        // that may be sampled may lose fast-clear and compression on some GPUs).
        let sampled = self.water.as_ref().is_some_and(|w| w.has_surfaces()) || (self.overlay_depth && self.options.sample_count > 1);
        if self.targets.as_ref().is_some_and(|t| t.size == size && t.layers == layers && t.sampled == sampled) {
            return;
        }
        let view = wgpu::TextureViewDescriptor { dimension: Some(if layers > 1 { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 }), ..Default::default() };
        let make = |format: wgpu::TextureFormat, label: &str, usage: wgpu::TextureUsages| {
            self.gpu
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
                    mip_level_count: 1,
                    sample_count: self.options.sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&view)
        };
        let depth = make(self.options.depth_format, "codebrix-hmd-graphics depth", if sampled { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::RENDER_ATTACHMENT });
        let msaa = (self.options.sample_count > 1).then(|| make(self.options.color_format, "codebrix-hmd-graphics multisample", wgpu::TextureUsages::RENDER_ATTACHMENT));
        self.targets = Some(Targets { size, sampled, layers, depth, msaa });
    }

    /// Records eye `eye`'s pass (0 left, 1 right) into `encoder`: clears to [`Scene::clear_color`]
    /// and draws [`Scene::draw_eye`] into `target` (a 2D view of the eye texture; its size sets
    /// the size of the scene's depth and multisample buffers) within `viewport` (the frame's part
    /// of the texture from the top-left corner, under a dynamic render scale; the whole texture
    /// otherwise). `timestamps` are passed to the render pass (the runtime's GPU timing).
    pub fn render_eye(&mut self, encoder: &mut wgpu::CommandEncoder, eye: usize, target: &wgpu::TextureView, viewport: (u32, u32), timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        self.render_eye_inner(encoder, eye, target, viewport, timestamps, None);
    }

    /// [`Scene::render_eye`], then `after(encoder, depth)` once the eye's picture is complete
    /// (after the HDR path's tone pass): `depth` is the eye's depth buffer as the scene left it
    /// ([`SceneOptions::depth_format`], [`SceneOptions::sample_count`] samples, usable as an
    /// attachment and - for a multisampled one - as a texture to read), so that a caller can
    /// draw things of its own (panels, an interface) depth-tested against the scene in passes
    /// of its own. Costs the depth buffer's store (it is discarded otherwise).
    pub fn render_eye_then(&mut self, encoder: &mut wgpu::CommandEncoder, eye: usize, target: &wgpu::TextureView, viewport: (u32, u32), timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>, after: &mut dyn FnMut(&mut wgpu::CommandEncoder, &wgpu::TextureView)) {
        self.overlay_depth = true;
        self.render_eye_inner(encoder, eye, target, viewport, timestamps, Some(after));
    }

    fn render_eye_inner(&mut self, encoder: &mut wgpu::CommandEncoder, eye: usize, target: &wgpu::TextureView, viewport: (u32, u32), timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>, mut after: Option<&mut dyn FnMut(&mut wgpu::CommandEncoder, &wgpu::TextureView)>) {
        // The frame's shadow maps first (once a frame, if the caller did not record them).
        self.render_shadows(encoder, None);
        let texture = target.texture();
        let size = (texture.width(), texture.height());
        self.ensure_targets(size);
        let keep_depth = if after.is_some() { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard };
        let targets = self.targets.take().expect("made above");
        // The HDR path: the pass draws into the half-float target; the post pass maps it into
        // `target` and takes the end timestamp.
        let hdr = self.models.hdr.then(|| {
            let gpu = &self.gpu;
            let options = &self.options;
            let post = self.post.get_or_insert_with(|| PostProcess::new(gpu.device(), gpu.queue(), options.color_format, options.sample_count));
            post.scene_target(size, self.bloom.as_ref())
        });
        let (pass_timestamps, post_timestamps) = match (&hdr, timestamps) {
            (Some(_), Some(t)) => (
                t.beginning_of_pass_write_index.is_some().then(|| wgpu::RenderPassTimestampWrites { end_of_pass_write_index: None, ..t.clone() }),
                t.end_of_pass_write_index.is_some().then_some(t),
            ),
            (_, t) => (t, None),
        };
        let (view, resolve) = match (&hdr, &targets.msaa) {
            (Some((attachment, resolve)), _) => (attachment, resolve.as_ref()),
            (None, Some(msaa)) => (msaa, Some(target)),
            (None, None) => (target, None),
        };
        let water = self.water.as_ref().is_some_and(|w| w.has_surfaces() && w.drawn() > 0) && self.fade.amount < 1.0;
        if water {
            // The water's frame: the solid part, the capture of what the eye sees, then the water
            // and the rest in a second pass on the same attachments.
            let (w, h) = (viewport.0.min(texture.width()).max(1), viewport.1.min(texture.height()).max(1));
            let format = if hdr.is_some() { crate::render::gpu::HDR_FORMAT } else { self.options.color_format };
            let (begin, end) = match (&hdr, pass_timestamps) {
                (_, Some(t)) => (t.beginning_of_pass_write_index.is_some().then(|| wgpu::RenderPassTimestampWrites { end_of_pass_write_index: None, ..t.clone() }), t.end_of_pass_write_index.is_some().then(|| wgpu::RenderPassTimestampWrites { beginning_of_pass_write_index: None, ..t })),
                (_, None) => (None, None),
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if eye == 0 { "codebrix-hmd-graphics left eye, solid" } else { "codebrix-hmd-graphics right eye, solid" }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: resolve, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(self.clear_color()), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &targets.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                    timestamp_writes: begin,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
                self.draw_eye_solid(&mut pass, eye);
            }
            let resolved = resolve.unwrap_or(view);
            let eye_stage = if eye == 0 { codebrix_hmd_gpu::pass_timer::stage::LEFT_EYE } else { codebrix_hmd_gpu::pass_timer::stage::RIGHT_EYE };
            self.mark(encoder, codebrix_hmd_gpu::pass_timer::stage::WATER_CAPTURE);
            let shadow_maps = self.models.shadow_maps();
            let water_renderer = self.water.as_mut().expect("checked above");
            water_renderer.ensure(format, shadow_maps);
            water_renderer.capture(encoder, resolved, format, &targets.depth, (w, h));
            self.mark(encoder, eye_stage);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(if eye == 0 { "codebrix-hmd-graphics left eye, water and the rest" } else { "codebrix-hmd-graphics right eye, water and the rest" }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: resolve, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } } })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &targets.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: keep_depth }), stencil_ops: None }),
                    timestamp_writes: end,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
                if let Some(water_renderer) = &self.water {
                    water_renderer.draw(&mut pass, eye, format);
                }
                self.draw_eye_rest(&mut pass, eye);
            }
            if hdr.is_some() {
                self.mark(encoder, codebrix_hmd_gpu::pass_timer::stage::POST);
            }
            if hdr.is_some()
                && let Some(post) = &mut self.post
            {
                post.finish(encoder, target, (w, h), self.models.tone, self.bloom.as_ref(), post_timestamps);
            }
            if let Some(after) = after.as_mut() {
                self.mark(encoder, codebrix_hmd_gpu::pass_timer::stage::PANELS);
                after(encoder, &targets.depth);
            }
            self.targets = Some(targets);
            return;
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if eye == 0 { "codebrix-hmd-graphics left eye" } else { "codebrix-hmd-graphics right eye" }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(self.clear_color()), store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &targets.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: keep_depth }), stencil_ops: None }),
                timestamp_writes: pass_timestamps,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (w, h) = (viewport.0.min(texture.width()).max(1), viewport.1.min(texture.height()).max(1));
            pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
            self.draw_eye(&mut pass, eye);
        }
        if hdr.is_some() {
            self.mark(encoder, codebrix_hmd_gpu::pass_timer::stage::POST);
        }
        if hdr.is_some()
            && let Some(post) = &mut self.post
        {
            let (w, h) = (viewport.0.min(texture.width()).max(1), viewport.1.min(texture.height()).max(1));
            post.finish(encoder, target, (w, h), self.models.tone, self.bloom.as_ref(), post_timestamps);
        }
        if let Some(after) = after.as_mut() {
            self.mark(encoder, codebrix_hmd_gpu::pass_timer::stage::PANELS);
            after(encoder, &targets.depth);
        }
        self.targets = Some(targets);
    }

    // ------------------------------------------------------------------ single-pass stereo

    /// Sets when both eyes are drawn in ONE pass (multiview; default [`MultiviewMode::Off`]).
    /// A caller that turns it on draws each frame with [`Scene::render_eyes`] (or begins a
    /// multiview pass itself and calls [`Scene::draw_eyes`] when [`Scene::multiview_frame`]
    /// says so); [`Scene::render_eye`] / [`Scene::draw_eye`] keep working for frames drawn in
    /// two passes.
    pub fn set_multiview(&mut self, mode: MultiviewMode) {
        let on = mode != MultiviewMode::Off && self.multiview_supported();
        if on && !self.premake_multiview.swap(true, std::sync::atomic::Ordering::Relaxed) {
            // The first time it may be used: the fixed one-pass pipelines (masks, sky, the
            // default ground variant) now, and the loading thread makes the models' twins with
            // their pipelines from now on - so that the first one-pass frame (an Auto switch in
            // the middle of a walk) makes no pipeline on the render thread.
            let device = self.gpu.device().clone();
            self.models.pipelines.fixed_mv(&device, false);
            let bits = usize::from(crate::render::models::tone_code(self.models.tone) as u8 + 1) * 8;
            self.models.pipelines.ensure_ground_mv(&device, false, bits);
            self.meshes.premake_multiview();
        }
        self.multiview_mode = mode;
    }

    /// The multiview setting.
    pub fn multiview_mode(&self) -> MultiviewMode {
        self.multiview_mode
    }

    /// True when the device can draw both eyes in one pass (`wgpu::Features::MULTIVIEW` and at
    /// least two views).
    pub fn multiview_supported(&self) -> bool {
        self.gpu.features().contains(wgpu::Features::MULTIVIEW) && self.gpu.limits().max_multiview_view_count >= 2
    }

    /// True when the frame the last [`Scene::prepare`] made is drawn in ONE pass (then draw it
    /// with [`Scene::render_eyes`] or [`Scene::draw_eyes`], NOT eye by eye).
    pub fn multiview_frame(&self) -> bool {
        self.multiview_now && self.models.multiview_prepared()
    }

    /// Whether the coming frame is drawn in one pass: the setting, the device, and nothing in
    /// the scene that needs each eye's picture on its own.
    fn multiview_wanted(&self) -> bool {
        // Water reads each eye's own capture: two passes.
        if !self.multiview_supported() || self.water.as_ref().is_some_and(|w| w.has_surfaces()) {
            return false;
        }
        match self.multiview_mode {
            MultiviewMode::Off => false,
            MultiviewMode::On => true,
            MultiviewMode::Auto => self.multiview_auto(),
        }
    }

    /// The measured policy of [`MultiviewMode::Auto`] (the numbers are in render/multiview.rs):
    /// one pass for a frame with heavy geometry (the last frame drew at least
    /// [`MULTIVIEW_AUTO_ON_TRIANGLES`] triangles per eye; it stays on until a frame draws fewer
    /// than [`MULTIVIEW_AUTO_OFF_TRIANGLES`], so it does not flip frame by frame), never on the HDR
    /// path (bloom, HDR tone mapping).
    fn multiview_auto(&self) -> bool {
        if self.models.hdr {
            return false;
        }
        let triangles = self.stats.triangles_per_eye;
        if self.multiview_now { triangles >= MULTIVIEW_AUTO_OFF_TRIANGLES } else { triangles >= MULTIVIEW_AUTO_ON_TRIANGLES }
    }

    /// Draws BOTH eyes into a multiview render pass the caller began (`multiview_mask` views 0
    /// and 1) on 2-layer attachments (colour of [`SceneOptions::color_format`] with
    /// [`SceneOptions::sample_count`] samples, depth of [`SceneOptions::depth_format`] cleared to
    /// 1.0), layer 0 the left eye; only when [`Scene::multiview_frame`] is true (otherwise this
    /// draws nothing). The same order as [`Scene::draw_eye`].
    pub fn draw_eyes(&mut self, pass: &mut wgpu::RenderPass<'_>) {
        if self.multiview_frame() {
            self.draw_eye(pass, BOTH_EYES);
        }
    }

    /// Records BOTH eyes into `encoder`: one multiview pass into `eyes` (a 2D-array view of the
    /// 2-layer eye texture, layer 0 the left eye; `layers` are the same texture's per-layer 2D
    /// views, used when the frame is drawn in two passes and by the HDR path's tone pass) when
    /// [`Scene::multiview_frame`] is true, two passes ([`Scene::render_eye`]) otherwise.
    /// `timestamps`' beginning index is written at the start of the first pass and its end index
    /// at the end of the last. The frame's work before the eyes ([`Scene::render_shadows`]) is
    /// recorded first if the caller did not.
    pub fn render_eyes(&mut self, encoder: &mut wgpu::CommandEncoder, eyes: &wgpu::TextureView, layers: [&wgpu::TextureView; 2], viewport: (u32, u32), timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        let begin = timestamps.as_ref().map(|t| wgpu::RenderPassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: t.beginning_of_pass_write_index, end_of_pass_write_index: None });
        let end = timestamps.as_ref().map(|t| wgpu::RenderPassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: None, end_of_pass_write_index: t.end_of_pass_write_index });
        let worked = self.render_shadows(encoder, begin.clone());
        let begin = if worked { None } else { begin };
        if !self.multiview_frame() {
            self.render_eye(encoder, 0, layers[0], viewport, begin);
            self.render_eye(encoder, 1, layers[1], viewport, end);
            return;
        }
        let texture = layers[0].texture();
        let size = (texture.width(), texture.height());
        self.ensure_targets_layers(size, 2);
        let targets = self.targets.take().expect("made above");
        let hdr = self.models.hdr.then(|| {
            let gpu = &self.gpu;
            let options = &self.options;
            let post = self.post.get_or_insert_with(|| PostProcess::new(gpu.device(), gpu.queue(), options.color_format, options.sample_count));
            post.scene_target_layers(size, self.bloom.as_ref(), 2)
        });
        let pass_timestamps = match (&hdr, &timestamps) {
            (Some(_), _) => begin,
            (None, Some(t)) => Some(wgpu::RenderPassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: begin.as_ref().and_then(|b| b.beginning_of_pass_write_index), end_of_pass_write_index: t.end_of_pass_write_index }),
            (None, None) => None,
        };
        let (view, resolve) = match (&hdr, &targets.msaa) {
            (Some((attachment, resolve)), _) => (attachment, resolve.as_ref()),
            (None, Some(msaa)) => (msaa, Some(eyes)),
            (None, None) => (eyes, None),
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("codebrix-hmd-graphics both eyes"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(self.clear_color()), store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &targets.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: pass_timestamps,
                occlusion_query_set: None,
                multiview_mask: both_views(),
            });
            let (w, h) = (viewport.0.min(size.0).max(1), viewport.1.min(size.1).max(1));
            pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
            self.draw_eye(&mut pass, BOTH_EYES);
        }
        if hdr.is_some()
            && let Some(post) = &mut self.post
        {
            let (w, h) = (viewport.0.min(size.0).max(1), viewport.1.min(size.1).max(1));
            post.finish_layer(encoder, layers[0], (w, h), self.models.tone, self.bloom.as_ref(), None, 0);
            post.finish_layer(encoder, layers[1], (w, h), self.models.tone, self.bloom.as_ref(), end, 1);
        }
        self.targets = Some(targets);
    }

    /// Descriptions of the model pipelines made on the render thread since the last call (each
    /// costs that frame tens of milliseconds: a diagnostic for missed refreshes; the loading
    /// thread makes the usual ones ahead).
    pub fn take_pipelines_made(&mut self) -> Vec<String> {
        std::mem::take(&mut self.models.pipelines.made).into_iter().map(|k| format!("{k:?}")).collect()
    }

    /// The events since the last call (models ready, clips finished), oldest first.
    pub fn take_events(&mut self) -> Vec<SceneEvent> {
        std::mem::take(&mut self.events)
    }

    /// The statistics of the last frame.
    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// The bytes of every model texture on the GPU (each shared texture once).
    pub fn texture_memory_bytes(&self) -> u64 {
        self.models.texture_memory_bytes() + self.textures.iter().map(|(_, t)| t.gpu.bytes).sum::<u64>()
    }

    /// The bytes of every model's vertex, index and skin buffers on the GPU.
    pub fn geometry_memory_bytes(&self) -> u64 {
        self.models.geometry_memory_bytes()
    }

    /// The GPU context the scene draws with.
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }
}

/// [`MultiviewMode::Auto`] turns one-pass drawing on from a frame of this many triangles per eye
/// (measured on the development GPU, Intel UHD 770, eyes in the layers of one texture as the
/// headset display makes them: one pass is 0.05-0.07 ms DEARER for 0-19 000 triangles per eye
/// and 0.7-1.6 ms CHEAPER for the game's forest, 234 000, and a temple, 390 000-420 000; the
/// threshold sits between, the crossing itself was not measured).
pub const MULTIVIEW_AUTO_ON_TRIANGLES: u64 = 64_000;
/// [`MultiviewMode::Auto`] turns one-pass drawing off again below this many triangles per eye.
pub const MULTIVIEW_AUTO_OFF_TRIANGLES: u64 = 48_000;

/// The fade overlay's pipeline for a colour format, for one eye or both in one pass (multiview).
fn fade_pipeline(device: &wgpu::Device, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, options: SceneOptions, format: wgpu::TextureFormat, multiview: bool) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("codebrix-hmd-graphics fade"),
        layout: Some(layout),
        vertex: wgpu::VertexState { module, entry_point: Some("vs_fade"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_fade"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState { format: options.depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
        multisample: wgpu::MultisampleState { count: options.sample_count, mask: !0, alpha_to_coverage_enabled: false },
        multiview_mask: if multiview { both_views() } else { None },
        cache: None,
    })
}
