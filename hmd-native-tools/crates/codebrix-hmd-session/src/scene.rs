//! The session's 3D scene: the application's scene commands ([`SceneCommand`]) applied to a
//! `codebrix_hmd_graphics::Scene` on the runtime's device, and what the scene publishes back
//! (resources ready, clips finished, animation states, poses, bounds, statistics).
//!
//! [`SceneBridge`] is owned by the session's application ([`crate::app::SessionApp`]) and runs
//! on the frame loop's thread: commands in the update stage, `prepare` and the eye passes in
//! the render stage. Without a GPU (a headless session for logic tests) there is no scene:
//! the commands are still accepted and their handles stay valid, but nothing is drawn,
//! models never become ready and clips never advance.
//!
//! # Handles and the scene's ids
//!
//! The application names everything by session handles (allocated synchronously by the
//! creating call); the scene has its own ids (made when the command is applied). The bridge
//! keeps the maps between them.
//!
//! # What waits for a model
//!
//! An instance may be created (and drawn from the moment its model is ready) before its
//! model has loaded, but its animation player, node visibility and pose overrides need the
//! model's clips and nodes: those commands are kept on the instance and replayed, in order,
//! in the frame the model becomes ready. A clip played that way starts in that frame.
//!
//! # Levels of detail
//!
//! A level-of-detail instance groups model instances (created with the "owned by a LOD"
//! flag, which keeps them out of the scene on their own). Once every level's model is ready
//! the bridge makes (or reuses) the scene's level-of-detail model for those models,
//! distances and hysteresis, and ONE scene instance of it. The FIRST level's instance stands
//! for the whole: its animation, look, visibility and node visibility go to that scene
//! instance (the levels of one thing have the same clips; the scene plays them by number on
//! whichever level is drawn); commands to the other levels' instances are kept but not drawn.
//! With a fade band the levels cross-fade (dithered); without, the switch is hard (the scene's
//! hysteresis band).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use codebrix_hmd_graphics as g;
use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3, Vec4};
use codebrix_hmd_runtime::codebrix_hmd_core::Pose;

use crate::events::{Event, EventKind};
use crate::handles::{Handle, HandleKind};
use crate::session::Shared;

#[path = "scene_effects.rs"]
pub mod effects;
pub use effects::{EffectCommand, EffectStateOut, ParticleConfig, WaterSurfaceSpec, WaveDisturbance};

/// Model-instance and mesh-instance flags (the C interface's `flags` of #47/#48/#51).
pub mod instance_flags {
    /// Drawn (while its model is ready).
    pub const VISIBLE: u32 = 1;
    /// Never culled against the eyes' views (the draw distance still applies).
    pub const NEVER_CULL: u32 = 2;
    /// Casts shadows (while shadows are on).
    pub const CASTS_SHADOWS: u32 = 4;
    /// Receives shadows (while shadows are on).
    pub const RECEIVES_SHADOWS: u32 = 8;
    /// Its pose (node matrices and local transforms) is published every frame.
    pub const PUBLISH_POSE: u32 = 16;
    /// A level of a level-of-detail instance: not drawn on its own.
    pub const OWNED_BY_LOD: u32 = 32;
}

/// What an instance's world matrix is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InstanceAnchor {
    /// The world.
    #[default]
    World,
    /// The head (the matrix follows the head with no frame of lag).
    Head,
    /// The left controller (hidden while it has no pose).
    LeftHand,
    /// The right controller (hidden while it has no pose).
    RightHand,
}

/// A material as the application describes it: the scene's `LitMaterial` with its texture
/// named by a session handle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialSpec {
    /// Everything but the texture (its `texture` is ignored).
    pub material: g::LitMaterial,
    /// The base-colour texture.
    pub texture: Option<Handle>,
}

/// One ground material as the application describes it (textures by session handle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundMaterialSpec {
    /// Base colour (sRGB texture).
    pub base_color: Option<Handle>,
    /// Normal map (OpenGL convention, linear).
    pub normal: Option<Handle>,
    /// Occlusion / roughness / metallic (linear).
    pub arm: Option<Handle>,
    /// Metres one repetition of the textures covers.
    pub tile_size: f32,
    /// Multiplies the base colour (linear RGB).
    pub tint: Vec3,
}

/// A ground as the application describes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundSpec {
    /// Centre (x, z).
    pub center: Vec2,
    /// Side length in metres (0 or less: endless).
    pub size: f32,
    /// Height of the plane.
    pub height: f32,
    /// The main material.
    pub primary: GroundMaterialSpec,
    /// The material in patches.
    pub secondary: Option<GroundMaterialSpec>,
    /// Patch size in metres.
    pub patch_size: f32,
}

/// How a played clip runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaySpec {
    /// The state id the application allocated (per instance).
    pub state_id: u32,
    /// The clip's index in the model's animations.
    pub clip: usize,
    /// Loop, ping-pong or once.
    pub loop_mode: g::AnimationLoopMode,
    /// Playback rate.
    pub speed: f32,
    /// Starting playhead, clip seconds.
    pub start_time: f32,
    /// Blend layer.
    pub layer: i32,
}

impl PlaySpec {
    fn options(&self) -> g::PlayOptions {
        g::PlayOptions { loop_mode: self.loop_mode, speed: self.speed, start_time: self.start_time, layer: self.layer, state_id: Some(self.state_id) }
    }
}

/// One animation command (the C interface's `CbhmdAnimCommand`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnimOp {
    /// Play a clip at weight 1, replacing its layer.
    Play(PlaySpec),
    /// Fade a clip in over `duration` while its layer fades out.
    CrossFade(PlaySpec, f32),
    /// Add a clip at `weight` without touching the others.
    Blend(PlaySpec, f32),
    /// Stop every clip.
    StopAll,
    /// Stop the clips of a layer.
    StopLayer(i32),
    /// Stop one state.
    StopState(u32),
    /// Change one state: `mask` bits 1 speed, 2 paused, 4 time, 8 normalized time.
    SetState {
        /// The state.
        state_id: u32,
        /// Which values to set.
        mask: u32,
        /// Speed.
        speed: f32,
        /// Paused.
        paused: bool,
        /// Playhead (clip seconds).
        time: f32,
        /// Playhead as a fraction.
        normalized_time: f32,
    },
    /// Fade one state to `weight` over `duration` (stopping it at zero when asked).
    FadeState {
        /// The state.
        state_id: u32,
        /// Target weight.
        weight: f32,
        /// Seconds of player time.
        duration: f32,
        /// Stop it when it reaches 0.
        stop_when_zero: bool,
    },
    /// Player-wide speed, pause and the most states it plays at once.
    Player {
        /// Speed.
        speed: f32,
        /// Paused.
        paused: bool,
        /// Most states (1..=8).
        max_states: u32,
    },
}

/// A scene change (one variant of [`crate::Command::Scene`]).
#[derive(Debug, Clone, PartialEq)]
pub enum SceneCommand {
    /// A texture from RGBA8 pixels (tightly packed rows, top first).
    TextureCreate {
        /// Its handle.
        handle: Handle,
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// The pixels.
        pixels: Arc<[u8]>,
        /// sRGB colour (else linear data).
        srgb: bool,
        /// Make a mip chain.
        mipmaps: bool,
        /// A label.
        label: Option<String>,
        /// The texture already made on the calling thread (its mip chain and upload): the
        /// frame loop only adds it (`pixels` is then empty). None without a GPU at that time.
        prepared: Option<PreparedHandle>,
    },
    /// New pixels for a texture (a rectangle, or all of it).
    TextureUpdate {
        /// The texture.
        handle: Handle,
        /// The rectangle (`pixels` hold only it), or None for all.
        rect: Option<g::PixelRect>,
        /// The pixels, tightly packed.
        pixels: Vec<u8>,
    },
    /// A mesh.
    MeshCreate {
        /// Its handle.
        handle: Handle,
        /// The geometry.
        data: Box<g::MeshData>,
    },
    /// A lit material.
    MaterialCreate {
        /// Its handle.
        handle: Handle,
        /// What it is.
        spec: MaterialSpec,
    },
    /// A material's new values.
    MaterialUpdate {
        /// The material.
        handle: Handle,
        /// What it is now.
        spec: MaterialSpec,
    },
    /// A mesh placed with a material.
    MeshInstanceCreate {
        /// Its handle.
        handle: Handle,
        /// The mesh.
        mesh: Handle,
        /// The material.
        material: Handle,
        /// Model to world (or to its anchor).
        world: Mat4,
        /// [`instance_flags`].
        flags: u32,
    },
    /// Another material for a mesh instance.
    MeshInstanceMaterial {
        /// The mesh instance.
        handle: Handle,
        /// The material.
        material: Handle,
    },
    /// The models of a CBMD blob (loaded on the scene's loading thread; textures shared by the
    /// models of one blob).
    ModelCreate {
        /// Their handles, one per model of the blob, in the blob's order.
        handles: Vec<Handle>,
        /// The blob (models and their textures).
        blob: Arc<[u8]>,
        /// The upload pace (None: at once).
        pace: Option<g::UploadPace>,
    },
    /// A texture-coordinate transform for one texture slot of one material of a model.
    ModelTextureTransform {
        /// The model.
        model: Handle,
        /// The material (the default material is the last index).
        material: usize,
        /// The slot.
        kind: g::ModelTextureKind,
        /// Matrix3x2 order.
        transform: [f32; 6],
    },
    /// A model instance.
    InstanceCreate {
        /// Its handle.
        handle: Handle,
        /// The model.
        model: Handle,
        /// Model to world (or to its anchor).
        world: Mat4,
        /// [`instance_flags`].
        flags: u32,
    },
    /// A model or mesh instance's world matrix.
    InstanceWorld {
        /// The instance.
        handle: Handle,
        /// Model to world (or to its anchor).
        world: Mat4,
    },
    /// A model instance's look.
    InstanceLook {
        /// The instance.
        handle: Handle,
        /// Tint (rgb) and alpha.
        tint: Vec4,
        /// Multiplies the emission of its materials.
        emissive_strength: f32,
        /// Light added on top of its own emission (linear RGB).
        highlight: Vec3,
    },
    /// Flags of a model or mesh instance: the bits of `mask` set to those of `flags`.
    InstanceFlags {
        /// The instance.
        handle: Handle,
        /// New values.
        flags: u32,
        /// Which bits.
        mask: u32,
    },
    /// What a model or mesh instance's world matrix is relative to.
    InstanceAnchor {
        /// The instance.
        handle: Handle,
        /// The anchor.
        anchor: InstanceAnchor,
    },
    /// Show or hide a node (-1: show every node).
    NodeVisible {
        /// The instance.
        handle: Handle,
        /// The node, or -1.
        node: i32,
        /// Shown.
        visible: bool,
    },
    /// Pose overrides: mode 0 set the listed, 1 clear the listed, 2 clear all.
    PoseOverride {
        /// The instance.
        handle: Handle,
        /// Nodes and their local transforms.
        nodes: Vec<(usize, g::NodeTransform)>,
        /// The mode.
        mode: u32,
    },
    /// A level-of-detail instance.
    LodCreate {
        /// Its handle.
        handle: Handle,
        /// Model to world.
        world: Mat4,
        /// The levels: their instances (made with OWNED_BY_LOD) and max distances.
        levels: Vec<(Vec<Handle>, f32)>,
        /// The fade band, a fraction of each switching distance (0: hard switches).
        fade_band: f32,
        /// The hysteresis band, metres.
        hysteresis: f32,
        /// Never culled against the eyes' views.
        never_cull: bool,
    },
    /// A level-of-detail instance's new values.
    LodUpdate {
        /// The level-of-detail instance.
        handle: Handle,
        /// Model to world.
        world: Mat4,
        /// The levels' max distances.
        distances: Vec<f32>,
        /// The fade band.
        fade_band: f32,
        /// The hysteresis band.
        hysteresis: f32,
        /// Never culled.
        never_cull: bool,
    },
    /// An animation command for a model instance.
    Anim {
        /// The instance.
        handle: Handle,
        /// What to do.
        op: AnimOp,
    },
    /// The sun and the ambient light.
    Lighting(g::Lighting),
    /// The directional lights besides the sun.
    DirectionalLights(Vec<g::DirectionalLight>),
    /// The image-based light: an environment, its intensity and its turn about +Y (None: the
    /// hemisphere ambient).
    ImageLighting(Option<(Handle, f32, f32)>),
    /// An environment shown as the sky: environment, blur, intensity, turn (None: the sky
    /// settings' gradient or none).
    Skybox(Option<(Handle, f32, f32, f32)>),
    /// A texture put into a model's material slot (None: the model's own again).
    ModelTexture {
        /// The model.
        model: Handle,
        /// The material (the default material is the last index).
        material: usize,
        /// The slot.
        kind: g::ModelTextureKind,
        /// The texture.
        texture: Option<Handle>,
    },
    /// Morph weights of one node of a model instance (node None: clear every override; empty
    /// weights: clear that node's).
    MorphWeights {
        /// The instance.
        handle: Handle,
        /// The node.
        node: Option<usize>,
        /// The first target written.
        first: usize,
        /// The weights.
        weights: Vec<f32>,
    },
    /// The effects of ABI 1.2 ([`effects`]).
    Effect(Box<EffectCommand>),
    /// The sky.
    Sky(g::SkySettings),
    /// The fog.
    Fog(g::Fog),
    /// The fade over the whole view.
    Fade(g::FadeSettings),
    /// A ground (kept on the GPU).
    GroundCreate {
        /// Its handle.
        handle: Handle,
        /// What it is.
        spec: GroundSpec,
    },
    /// The ground drawn from now on (None: no ground).
    GroundUse(Option<Handle>),
    /// The tone curve and an exposure multiplied into the lighting's.
    ToneMapping {
        /// The curve.
        operator: g::ToneMapOperator,
        /// Multiplies the lighting's exposure (1: as the lighting says).
        exposure: f32,
        /// The HDR path (a half-float target and a tone pass).
        hdr: bool,
    },
    /// Quality settings and whether the hidden-area mask is drawn.
    Quality {
        /// The settings.
        quality: g::QualitySettings,
        /// The hidden-area mask.
        hidden_area_mask: bool,
    },
    /// The manual comfort vignette, 0 to 1.
    Vignette(f32),
}

impl SceneCommand {
    /// The bytes this command counts against the queue's capacity (beyond the fixed overhead).
    pub fn bytes(&self) -> u64 {
        match self {
            SceneCommand::TextureCreate { pixels, .. } => pixels.len() as u64,
            SceneCommand::TextureUpdate { pixels, .. } => pixels.len() as u64,
            SceneCommand::MeshCreate { data, .. } => (data.vertices.len() * 48 + data.indices.len() * 4) as u64,
            // A model blob is NOT counted: it goes to the loading thread as it is (shared, never
            // copied again) and a temple's is larger than the whole queue; counting it would make
            // one load wait for the next frame and refuse two in a row on a headless session.
            SceneCommand::ModelCreate { .. } => 0,
            SceneCommand::PoseOverride { nodes, .. } => (nodes.len() * 48) as u64,
            SceneCommand::LodCreate { levels, .. } => levels.iter().map(|l| l.0.len() as u64 * 8 + 4).sum(),
            SceneCommand::MorphWeights { weights, .. } => weights.len() as u64 * 4,
            SceneCommand::DirectionalLights(l) => l.len() as u64 * 24,
            SceneCommand::Effect(e) => e.bytes(),
            _ => 0,
        }
    }
}

/// A texture made on the calling thread, carried by its creating command (compared by identity).
#[derive(Debug, Clone)]
pub struct PreparedHandle(pub Arc<g::PreparedTexture>);

impl PartialEq for PreparedHandle {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One animation state as published after a frame (the C interface's `CbhmdAnimState`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AnimStateOut {
    /// The state's id.
    pub state_id: u32,
    /// The clip.
    pub clip: i32,
    /// The layer.
    pub layer: i32,
    /// 1 active, 2 fading, 4 finished, 8 finished last frame, 16 looped last frame, 32 paused.
    pub flags: u32,
    /// Playhead, clip seconds.
    pub time: f32,
    /// Playhead as a fraction of the duration.
    pub normalized_time: f32,
    /// Blend weight.
    pub weight: f32,
    /// Speed.
    pub speed: f32,
    /// Times a looping clip wrapped.
    pub loop_count: u32,
}

/// A published pose (node world matrices and local transforms).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PoseOut {
    /// World matrix of every node (node matrix times the instance's world).
    pub node_worlds: Vec<Mat4>,
    /// Local transform of every node (the clips' values; overrides not included).
    pub node_locals: Vec<g::NodeTransform>,
    /// Counts publications (1 for the first).
    pub version: u64,
}

/// What the frame loop publishes for callers to read synchronously.
#[derive(Debug, Default)]
pub struct Tables {
    /// The frame these tables belong to.
    pub frame: u64,
    /// Animation states per model instance (instances that were ever animated).
    pub anim: HashMap<Handle, Vec<AnimStateOut>>,
    /// Poses of instances with PUBLISH_POSE.
    pub poses: HashMap<Handle, PoseOut>,
    /// World-space culling bounds of model instances (as last applied).
    pub bounds: HashMap<Handle, (Vec3, Vec3)>,
    /// Statistics of the scene's last frame.
    pub stats: g::FrameStats,
    /// What each level-of-detail instance drew in the last frame.
    pub lod: HashMap<Handle, g::LodState>,
    /// Particle systems' and wave fields' states.
    pub effects: HashMap<Handle, EffectStateOut>,
    /// The sizes each environment was baked at.
    pub environments: HashMap<Handle, g::EnvironmentInfo>,
    /// The water of the last frame.
    pub water: g::WaterStats,
}

/// A model instance as the bridge keeps it.
#[derive(Debug)]
struct Inst {
    model: Handle,
    /// The scene's instance (None while it waits for its LOD, or after its model went).
    id: Option<g::InstanceId>,
    /// Its level-of-detail instance, when it is a level of one.
    lod: Option<Handle>,
    world: Mat4,
    anchor: InstanceAnchor,
    flags: u32,
    look: g::InstanceLook,
    emissive_strength: f32,
    /// Commands that need the model ready, in order.
    waiting: Vec<SceneCommand>,
    /// Ever animated (its states are published).
    animated: bool,
    pose_version: u64,
    /// Made this frame: the commands that need the model, applied to it standalone this frame,
    /// are kept so that a level-of-detail instance made from it in the same batch takes them.
    fresh: bool,
    history: Vec<SceneCommand>,
}

#[derive(Debug)]
struct MeshInst {
    id: Option<g::MeshInstanceId>,
    mesh: Option<g::MeshId>,
    world: Mat4,
    anchor: InstanceAnchor,
    visible: bool,
}

#[derive(Debug)]
struct Lod {
    world: Mat4,
    levels: Vec<(Vec<Handle>, f32)>,
    hysteresis: f32,
    fade_band: f32,
    never_cull: bool,
    /// The scene's level-of-detail model and instance once made.
    made: Option<(g::ModelId, g::InstanceId)>,
}

/// The session's scene (see the [module documentation](self)).
pub struct SceneBridge {
    scene: Option<g::Scene>,
    textures: HashMap<Handle, g::TextureId>,
    meshes: HashMap<Handle, g::MeshId>,
    materials: HashMap<Handle, g::MaterialId>,
    mesh_instances: HashMap<Handle, MeshInst>,
    models: HashMap<Handle, g::ModelId>,
    model_handles: HashMap<g::ModelId, Handle>,
    ready_models: HashSet<Handle>,
    instances: HashMap<Handle, Inst>,
    instance_handles: HashMap<g::InstanceId, Handle>,
    lods: HashMap<Handle, Lod>,
    lod_models: HashMap<Vec<u64>, g::ModelId>,
    grounds: HashMap<Handle, g::GroundId>,
    default_ground: Option<g::GroundId>,
    masks: Option<[Vec<Vec2>; 2]>,
    hidden_area_mask: bool,
    /// The manual comfort vignette.
    pub vignette: f32,
    /// The lighting as the application set it and the tone mapping's exposure (the scene is
    /// given their product).
    lighting: g::Lighting,
    tone_exposure: f32,
    /// Instances whose bounds must be published again.
    bounds_dirty: HashSet<Handle>,
    /// Errors met while applying (become GraphicsError events).
    errors: Vec<String>,
    /// The effects' maps.
    effects: effects::Effects,
    /// The fade over the view (drawn by the runtime's interface, over the application's panels
    /// and the controllers in the hand: see `codebrix_hmd_runtime::Control::fade`).
    pub fade: g::FadeSettings,
    /// Models are loaded unpaced (the session's loading display is up: [`crate::loading`]).
    pub unpaced: bool,
}

impl Default for SceneBridge {
    fn default() -> Self {
        SceneBridge {
            scene: None,
            textures: HashMap::new(),
            meshes: HashMap::new(),
            materials: HashMap::new(),
            mesh_instances: HashMap::new(),
            models: HashMap::new(),
            model_handles: HashMap::new(),
            ready_models: HashSet::new(),
            instances: HashMap::new(),
            instance_handles: HashMap::new(),
            lods: HashMap::new(),
            lod_models: HashMap::new(),
            grounds: HashMap::new(),
            default_ground: None,
            masks: None,
            hidden_area_mask: true,
            vignette: 0.0,
            lighting: g::Lighting::default(),
            tone_exposure: 1.0,
            bounds_dirty: HashSet::new(),
            errors: Vec::new(),
            effects: effects::Effects::default(),
            fade: g::FadeSettings::default(),
            unpaced: false,
        }
    }
}

fn anchor_world(anchor: InstanceAnchor, anchors: &[Option<Mat4>; 3]) -> Option<Mat4> {
    match anchor {
        InstanceAnchor::World => Some(Mat4::IDENTITY),
        InstanceAnchor::Head => anchors[0],
        InstanceAnchor::LeftHand => anchors[1],
        InstanceAnchor::RightHand => anchors[2],
    }
}

/// A pose as a matrix.
pub fn pose_matrix(p: &Pose) -> Mat4 {
    Mat4::from_rotation_translation(p.orientation, p.position)
}

impl SceneBridge {
    /// Makes the scene on the session's GPU: `sample_count` 1 or 4, `max_anisotropy` 1 to 16;
    /// the default look of a session (the runtime's sky and fog colours, an endless grey
    /// ground in patches) until the application sets its own; the hidden-area masks from
    /// `optics` when known.
    pub fn init(&mut self, gpu: &codebrix_hmd_gpu::GpuContext, color_format: g::wgpu::TextureFormat, depth_format: g::wgpu::TextureFormat, sample_count: u32, max_anisotropy: u16, optics: Option<&codebrix_hmd_runtime::codebrix_hmd_core::StereoOptics>) {
        let mut scene = g::Scene::new(gpu, g::SceneOptions { color_format, depth_format, sample_count, max_anisotropy });
        // The fade is drawn last, by the runtime's interface (over the application's panels).
        scene.set_fade_drawn(false);
        let env = codebrix_hmd_runtime::boxes::Environment::default();
        scene.set_fog(g::Fog { color: Vec3::from(env.fog_colour), start: env.fog_start, end: env.fog_end, max_amount: env.fog_max });
        scene.set_sky(g::SkySettings { zenith: Vec3::from(env.sky_zenith), ..g::SkySettings::default() });
        // The runtime's ground colours were drawn unlit; the scene lights its ground with the
        // default sun and ambient (about 2 from straight up after the exposure), so the colours
        // are divided by that to look as the runtime's default did.
        let light = {
            let l = g::Lighting::default();
            (l.sun_color.y * (-l.sun_direction.normalize().y).max(0.0) + l.sky_ambient.y) * l.exposure
        };
        let ground = g::GroundSettings {
            center: Vec2::ZERO,
            size: 0.0,
            height: 0.0,
            primary: g::GroundMaterial::color(Vec3::from(env.ground[0]) / light),
            secondary: Some(g::GroundMaterial::color(Vec3::from(env.ground[1]) / light)),
            patch_size: env.ground_scale,
        };
        if let Ok(id) = scene.create_ground(&ground) {
            scene.use_ground(Some(id));
            self.default_ground = Some(id);
        }
        if let Some(optics) = optics {
            let masks = [0usize, 1].map(|eye| {
                let optic = &optics.eyes[eye];
                g::hidden_area_mask(32, |uv| {
                    let tangent = optic.fov.uv_to_tangent(codebrix_hmd_runtime::codebrix_hmd_core::glam::DVec2::new(f64::from(uv.x), f64::from(uv.y)));
                    (0..3).any(|channel| optic.tangent_to_panel(channel, tangent).is_some_and(|panel| optic.is_visible(panel)))
                })
            });
            for (eye, m) in masks.iter().enumerate() {
                scene.set_eye_mask(eye, m);
            }
            self.masks = Some(masks);
        }
        self.scene = Some(scene);
    }

    /// The scene (None without a GPU).
    pub fn scene(&mut self) -> Option<&mut g::Scene> {
        self.scene.as_mut()
    }

    /// The scene's texture a session handle names.
    pub fn texture_of(&self, h: Handle) -> Option<g::TextureId> {
        self.textures.get(&h).copied()
    }

    /// What the loading state's readiness is judged by ([`crate::loading::Readiness`]): the models
    /// known and those made or failed, instances with commands waiting for their model, levels of
    /// detail not made yet.
    pub fn readiness(&self) -> crate::loading::Readiness {
        let pending = self.scene.as_ref().map_or(0, |s| s.pending_model_count()) as u32;
        let models = self.models.len() as u32;
        // An instance (or a level of detail) waits only on a model still being made: one whose
        // model failed is done (it is never drawn, and its failure was reported).
        let loading = |h: &Handle| -> bool {
            let (Some(scene), Some(inst)) = (self.scene.as_ref(), self.instances.get(h)) else { return false };
            self.models.get(&inst.model).is_some_and(|id| scene.model_is_pending(*id))
        };
        crate::loading::Readiness {
            models,
            models_done: models.saturating_sub(pending),
            instances_waiting: self.instances.iter().filter(|(h, i)| !i.waiting.is_empty() && loading(h)).count() as u32,
            lods_waiting: self.lods.values().filter(|l| l.made.is_none() && l.levels.iter().flat_map(|(hs, _)| hs.iter()).any(&loading)).count() as u32,
        }
    }

    /// Models known, and those ready (for the slow-frame report).
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Models ready to draw.
    pub fn ready_model_count(&self) -> usize {
        self.ready_models.len()
    }

    /// A view of the texture (also an animated texture) a session handle names, with its size.
    pub fn texture_view(&self, h: Handle) -> Option<(g::wgpu::TextureView, (u32, u32))> {
        let scene = self.scene.as_ref()?;
        let id = *self.textures.get(&h)?;
        Some((scene.texture_view(id)?, scene.texture_size(id)?))
    }

    /// The world bounds of every visible instance (model instances, mesh instances, levels of
    /// detail under their first level's instance), for ray casts.
    pub fn ray_instances(&self) -> Vec<(Handle, Vec3, Vec3)> {
        let mut out = Vec::new();
        let Some(scene) = self.scene.as_ref() else { return out };
        for (&id, &h) in &self.instance_handles {
            if let Some(b) = scene.instance_bounds(id)
                && !b.is_empty()
                && scene.lod_state(id).is_some_and(|s| !matches!(s, g::LodState::NotDrawn))
            {
                out.push((h, b.min, b.max));
            }
        }
        for (&h, e) in &self.mesh_instances {
            if let (Some(id), Some(mesh)) = (e.id, e.mesh)
                && e.visible
                && let Some((bounds, _)) = scene.mesh_info(mesh)
            {
                let b = bounds.transformed(&scene.mesh_instance_world(id).unwrap_or(e.world));
                out.push((h, b.min, b.max));
            }
        }
        out
    }

    fn error(&mut self, message: String) {
        self.errors.push(message);
    }

    fn texture_id(&self, h: Option<Handle>) -> Result<Option<g::TextureId>, String> {
        match h {
            None => Ok(None),
            Some(h) => self.textures.get(&h).copied().map(Some).ok_or_else(|| format!("texture {:#x} does not exist (destroyed, or its creation failed)", h.0)),
        }
    }

    fn material_of(&self, spec: &MaterialSpec) -> Result<g::LitMaterial, String> {
        Ok(g::LitMaterial { texture: self.texture_id(spec.texture)?, ..spec.material })
    }

    fn ground_material(&self, m: &GroundMaterialSpec) -> Result<g::GroundMaterial, String> {
        Ok(g::GroundMaterial { base_color: self.texture_id(m.base_color)?, normal: self.texture_id(m.normal)?, arm: self.texture_id(m.arm)?, tile_size: m.tile_size, tint: m.tint })
    }

    /// Applies one scene command (the update stage). `anchors`: the head's and hands' world
    /// matrices this frame.
    pub fn apply(&mut self, command: SceneCommand, shared: &Shared, anchors: &[Option<Mat4>; 3]) {
        // Commands that need the instance's model ready wait on the instance.
        if let SceneCommand::Anim { handle, .. } | SceneCommand::NodeVisible { handle, .. } | SceneCommand::PoseOverride { handle, .. } | SceneCommand::MorphWeights { handle, .. } = &command {
            let handle = *handle;
            if !self.instance_ready(handle) {
                if let Some(inst) = self.instances.get_mut(&handle) {
                    if matches!(command, SceneCommand::Anim { .. }) {
                        inst.animated = true;
                    }
                    inst.waiting.push(command);
                }
                return;
            }
        }
        if let SceneCommand::Anim { handle, .. } | SceneCommand::NodeVisible { handle, .. } | SceneCommand::PoseOverride { handle, .. } | SceneCommand::MorphWeights { handle, .. } = &command
            && let Some(inst) = self.instances.get_mut(handle)
            && inst.fresh
            && inst.lod.is_none()
        {
            inst.history.push(command.clone());
        }
        if let Err(e) = self.apply_now(command, shared, anchors) {
            self.error(e);
        }
    }

    /// Whether commands that need the model can run on instance `h` now: the scene object
    /// that draws it exists (its LOD's, for a level) and its model is ready.
    fn can_run(&self, h: Handle) -> bool {
        let Some(inst) = self.instances.get(&h) else { return false };
        self.scene.is_some() && self.drawn_id(h).is_some() && self.ready_models.contains(&inst.model)
    }

    /// [`can_run`](Self::can_run) and nothing waits before it.
    fn instance_ready(&self, h: Handle) -> bool {
        self.can_run(h) && self.instances.get(&h).is_some_and(|i| i.waiting.is_empty())
    }

    fn apply_now(&mut self, command: SceneCommand, shared: &Shared, anchors: &[Option<Mat4>; 3]) -> Result<(), String> {
        match command {
            SceneCommand::TextureCreate { handle, width, height, pixels, srgb, mipmaps, label, prepared } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let made = prepared.as_ref().and_then(|p| scene.insert_texture(&p.0));
                let id = match made {
                    Some(id) => id,
                    None => {
                        let options = g::TextureOptions { srgb, mipmaps, alpha_cutoff: None, label };
                        scene.create_texture(width, height, &pixels, &options).map_err(|e| format!("a texture could not be made: {e}"))?
                    }
                };
                self.textures.insert(handle, id);
                shared.mark_ready(handle);
            }
            SceneCommand::TextureUpdate { handle, rect, pixels } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.textures.get(&handle).copied()) else { return Ok(()) };
                scene.update_texture(id, rect, &pixels).map_err(|e| format!("a texture could not be updated: {e}"))?;
            }
            SceneCommand::MeshCreate { handle, data } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_mesh(&data).map_err(|e| format!("a mesh could not be made: {e}"))?;
                self.meshes.insert(handle, id);
                shared.mark_ready(handle);
            }
            SceneCommand::MaterialCreate { handle, spec } => {
                let material = self.material_of(&spec)?;
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_material(&material).map_err(|e| format!("a material could not be made: {e}"))?;
                self.materials.insert(handle, id);
                shared.mark_ready(handle);
            }
            SceneCommand::MaterialUpdate { handle, spec } => {
                let material = self.material_of(&spec)?;
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.materials.get(&handle).copied()) else { return Ok(()) };
                scene.set_material(id, &material).map_err(|e| format!("a material could not be changed: {e}"))?;
            }
            SceneCommand::MeshInstanceCreate { handle, mesh, material, world, flags } => {
                let mut entry = MeshInst { id: None, mesh: self.meshes.get(&mesh).copied(), world, anchor: InstanceAnchor::World, visible: flags & instance_flags::VISIBLE != 0 };
                if let (Some(scene), Some(m), Some(mat)) = (self.scene.as_mut(), self.meshes.get(&mesh).copied(), self.materials.get(&material).copied()) {
                    let id = scene.create_mesh_instance(m, mat, world);
                    scene.set_mesh_instance_visible(id, entry.visible);
                    entry.id = Some(id);
                } else if self.scene.is_some() {
                    self.mesh_instances.insert(handle, entry);
                    return Err("a mesh instance names a mesh or material that does not exist (destroyed, or its creation failed)".to_string());
                }
                self.mesh_instances.insert(handle, entry);
            }
            SceneCommand::MeshInstanceMaterial { handle, material } => {
                let (Some(scene), Some(e), Some(mat)) = (self.scene.as_mut(), self.mesh_instances.get(&handle), self.materials.get(&material).copied()) else { return Ok(()) };
                if let Some(id) = e.id {
                    scene.set_mesh_instance_material(id, mat);
                }
            }
            SceneCommand::ModelCreate { handles, blob, pace } => {
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                // Under the loading display models are loaded at full speed (the pace protects
                // frames only while the world is visible).
                let pace = if self.unpaced { None } else { pace };
                match scene.load_model(blob, pace) {
                    Ok(ids) => {
                        for (&handle, &id) in handles.iter().zip(&ids) {
                            self.models.insert(handle, id);
                            self.model_handles.insert(id, handle);
                        }
                    }
                    Err(e) => {
                        for &handle in &handles {
                            shared.mark_failed(handle, &format!("the model could not be read: {e}"));
                        }
                    }
                }
            }
            SceneCommand::ModelTextureTransform { model, material, kind, transform } => {
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.models.get(&model).copied()) else { return Ok(()) };
                if !scene.set_material_texture_transform(id, material, kind, transform) {
                    return Err(format!("material {material} of the model does not exist (or the model is not loaded yet)"));
                }
            }
            SceneCommand::InstanceCreate { handle, model, world, flags } => {
                let mut inst = Inst { model, id: None, lod: None, world, anchor: InstanceAnchor::World, flags, look: g::InstanceLook::default(), emissive_strength: 1.0, waiting: Vec::new(), animated: false, pose_version: 0, fresh: true, history: Vec::new() };
                if flags & instance_flags::OWNED_BY_LOD == 0
                    && let (Some(scene), Some(m)) = (self.scene.as_mut(), self.models.get(&model).copied())
                {
                    let id = scene.create_instance(m, world);
                    scene.set_instance_visible(id, flags & instance_flags::VISIBLE != 0);
                    scene.set_instance_never_cull(id, flags & instance_flags::NEVER_CULL != 0);
                    scene.set_instance_shadows(id, flags & instance_flags::CASTS_SHADOWS != 0, flags & instance_flags::RECEIVES_SHADOWS != 0);
                    inst.id = Some(id);
                    self.instance_handles.insert(id, handle);
                }
                self.instances.insert(handle, inst);
                self.bounds_dirty.insert(handle);
            }
            SceneCommand::InstanceWorld { handle, world } => {
                if let Some(e) = self.mesh_instances.get_mut(&handle) {
                    e.world = world;
                    let placed = anchor_world(e.anchor, anchors).map(|a| a * world);
                    if let (Some(scene), Some(id), Some(w)) = (self.scene.as_mut(), e.id, placed) {
                        scene.set_mesh_instance_world(id, w);
                    }
                } else if let Some(inst) = self.instances.get_mut(&handle) {
                    inst.world = world;
                    let placed = anchor_world(inst.anchor, anchors).map(|a| a * world);
                    if inst.lod.is_none()
                        && let (Some(scene), Some(id), Some(w)) = (self.scene.as_mut(), inst.id, placed)
                    {
                        scene.set_instance_world(id, w);
                    }
                    self.bounds_dirty.insert(handle);
                }
            }
            SceneCommand::InstanceLook { handle, tint, emissive_strength, highlight } => {
                let Some(inst) = self.instances.get_mut(&handle) else { return Ok(()) };
                inst.look = g::InstanceLook { tint: tint.clamp(Vec4::ZERO, Vec4::ONE), highlight };
                inst.emissive_strength = emissive_strength;
                let look = inst.look;
                let drawn = self.drawn_id(handle);
                if let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) {
                    scene.set_instance_look(id, look);
                    scene.set_instance_emissive_strength(id, emissive_strength);
                }
            }
            SceneCommand::InstanceFlags { handle, flags, mask } => {
                if let Some(e) = self.mesh_instances.get_mut(&handle) {
                    if mask & instance_flags::VISIBLE != 0 {
                        e.visible = flags & instance_flags::VISIBLE != 0;
                    }
                    let visible = e.visible && anchor_world(e.anchor, anchors).is_some();
                    if let (Some(scene), Some(id)) = (self.scene.as_mut(), e.id) {
                        scene.set_mesh_instance_visible(id, visible);
                    }
                } else if let Some(inst) = self.instances.get_mut(&handle) {
                    inst.flags = (inst.flags & !mask) | (flags & mask);
                    let f = inst.flags;
                    let visible = f & instance_flags::VISIBLE != 0 && anchor_world(inst.anchor, anchors).is_some();
                    let lod = inst.lod;
                    let drawn = self.drawn_id(handle);
                    let lod_never_cull = lod.and_then(|l| self.lods.get(&l)).is_some_and(|l| l.never_cull);
                    if let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) {
                        scene.set_instance_visible(id, visible);
                        scene.set_instance_never_cull(id, f & instance_flags::NEVER_CULL != 0 || lod_never_cull);
                        scene.set_instance_shadows(id, f & instance_flags::CASTS_SHADOWS != 0, f & instance_flags::RECEIVES_SHADOWS != 0);
                    }
                }
            }
            SceneCommand::InstanceAnchor { handle, anchor } => {
                if let Some(e) = self.mesh_instances.get_mut(&handle) {
                    e.anchor = anchor;
                } else if let Some(inst) = self.instances.get_mut(&handle) {
                    inst.anchor = anchor;
                }
                self.follow_anchors(anchors);
            }
            SceneCommand::NodeVisible { handle, node, visible } => {
                let drawn = self.drawn_id(handle);
                let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) else { return Ok(()) };
                if node < 0 {
                    scene.show_all_nodes(id);
                } else if !scene.set_node_visible(id, node as usize, visible) {
                    return Err(format!("node {node} does not exist in the instance's model"));
                }
            }
            SceneCommand::PoseOverride { handle, nodes, mode } => {
                let drawn = self.drawn_id(handle);
                let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) else { return Ok(()) };
                match mode {
                    0 => {
                        for (node, local) in nodes {
                            scene.set_pose_override(id, node, local);
                        }
                    }
                    1 => {
                        for (node, _) in nodes {
                            scene.clear_pose_override(id, node);
                        }
                    }
                    _ => {
                        scene.clear_pose_overrides(id);
                    }
                }
            }
            SceneCommand::LodCreate { handle, world, levels, fade_band, hysteresis, never_cull } => {
                for (instances, _) in &levels {
                    for i in instances {
                        if let Some(inst) = self.instances.get_mut(i) {
                            inst.lod = Some(handle);
                            // A level made as an ordinary instance stops being drawn alone; what was
                            // applied to it this frame goes to the level-of-detail instance.
                            if let Some(id) = inst.id.take() {
                                self.instance_handles.remove(&id);
                                if let Some(scene) = self.scene.as_mut() {
                                    scene.destroy_instance(id);
                                }
                                let mut replay = std::mem::take(&mut inst.history);
                                replay.append(&mut inst.waiting);
                                inst.waiting = replay;
                            }
                        }
                    }
                }
                self.lods.insert(handle, Lod { world, levels, hysteresis, fade_band: fade_band.clamp(0.0, 1.0), never_cull, made: None });
                self.make_lods(shared);
            }
            SceneCommand::LodUpdate { handle, world, distances, fade_band, hysteresis, never_cull } => {
                let Some(lod) = self.lods.get_mut(&handle) else { return Ok(()) };
                lod.world = world;
                let fade_band = fade_band.clamp(0.0, 1.0);
                let mut changed = (lod.hysteresis - hysteresis).abs() > 0.0 || lod.fade_band != fade_band;
                lod.hysteresis = hysteresis;
                lod.fade_band = fade_band;
                lod.never_cull = never_cull;
                if let (Some(scene), Some((_, id))) = (self.scene.as_mut(), lod.made) {
                    scene.set_instance_never_cull(id, never_cull);
                }
                for (level, d) in lod.levels.iter_mut().zip(distances) {
                    changed |= level.1 != d;
                    level.1 = d;
                }
                if changed && let Some((_, id)) = lod.made.take() {
                    // A new level-of-detail model: the instance is made again.
                    if let Some(scene) = self.scene.as_mut() {
                        scene.destroy_instance(id);
                    }
                    self.instance_handles.remove(&id);
                    self.make_lods(shared);
                } else if let (Some(scene), Some((_, id))) = (self.scene.as_mut(), lod.made) {
                    scene.set_instance_world(id, world);
                }
            }
            SceneCommand::Anim { handle, op } => {
                if let Some(inst) = self.instances.get_mut(&handle) {
                    inst.animated = true;
                }
                let drawn = self.drawn_id(handle);
                let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) else { return Ok(()) };
                let Some(mut player) = scene.animation(id) else { return Ok(()) };
                let result = match op {
                    AnimOp::Play(p) => player.play(p.clip, p.options()).map(|_| ()),
                    AnimOp::CrossFade(p, d) => player.cross_fade(p.clip, d, p.options()).map(|_| ()),
                    AnimOp::Blend(p, w) => player.blend(p.clip, w, p.options()).map(|_| ()),
                    AnimOp::StopAll => {
                        player.stop();
                        Ok(())
                    }
                    AnimOp::StopLayer(layer) => {
                        player.stop_layer(layer);
                        Ok(())
                    }
                    AnimOp::StopState(id) => {
                        player.stop_state_id(id);
                        Ok(())
                    }
                    AnimOp::SetState { state_id, mask, speed, paused, time, normalized_time } => {
                        if let Some(s) = player.state_by_id_mut(state_id) {
                            if mask & 1 != 0 {
                                s.speed = speed;
                            }
                            if mask & 2 != 0 {
                                s.paused = paused;
                            }
                            if mask & 4 != 0 {
                                s.set_time(time);
                            }
                            if mask & 8 != 0 {
                                s.set_normalized_time(normalized_time);
                            }
                        }
                        Ok(())
                    }
                    AnimOp::FadeState { state_id, weight, duration, stop_when_zero } => {
                        if let Some(s) = player.state_by_id_mut(state_id) {
                            s.fade_to(weight, duration, stop_when_zero);
                        }
                        Ok(())
                    }
                    AnimOp::Player { speed, paused, max_states } => {
                        player.set_speed(speed);
                        player.set_paused(paused);
                        player.set_max_states(max_states as usize);
                        Ok(())
                    }
                };
                result.map_err(|e| format!("an animation command failed: {e}"))?;
            }
            SceneCommand::Lighting(l) => {
                self.lighting = l;
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_lighting(g::Lighting { exposure: l.exposure * self.tone_exposure, ..l });
                }
            }
            SceneCommand::DirectionalLights(lights) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_directional_lights(&lights);
                }
            }
            SceneCommand::ImageLighting(light) => self.image_lighting(light)?,
            SceneCommand::Skybox(sky) => self.skybox(sky)?,
            SceneCommand::ModelTexture { model, material, kind, texture } => {
                let texture = match texture {
                    Some(t) => Some(self.textures.get(&t).copied().ok_or_else(|| format!("texture {:#x} does not exist (destroyed, or its creation failed)", t.0))?),
                    None => None,
                };
                let (Some(scene), Some(id)) = (self.scene.as_mut(), self.models.get(&model).copied()) else { return Ok(()) };
                if !scene.set_material_texture(id, material, kind, texture) {
                    return Err(format!("material {material} of the model does not exist (or the model is not loaded yet)"));
                }
            }
            SceneCommand::MorphWeights { handle, node, first, weights } => {
                let drawn = self.drawn_id(handle);
                let (Some(scene), Some(id)) = (self.scene.as_mut(), drawn) else { return Ok(()) };
                match node {
                    None => {
                        scene.clear_morph_weights(id, None);
                    }
                    Some(n) if weights.is_empty() => {
                        scene.clear_morph_weights(id, Some(n));
                    }
                    Some(n) => {
                        if !scene.set_morph_weights(id, n, first, &weights) {
                            return Err(format!("node {n} of the instance's model has no mesh with morph targets"));
                        }
                    }
                }
            }
            SceneCommand::Effect(e) => self.apply_effect(*e, shared)?,
            SceneCommand::Sky(s) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_sky(s);
                }
            }
            SceneCommand::Fog(f) => {
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_fog(f);
                }
            }
            SceneCommand::Fade(f) => {
                self.fade = f;
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_fade(f);
                }
            }
            SceneCommand::GroundCreate { handle, spec } => {
                let settings = g::GroundSettings {
                    center: spec.center,
                    size: spec.size,
                    height: spec.height,
                    primary: self.ground_material(&spec.primary)?,
                    secondary: match &spec.secondary {
                        Some(s) => Some(self.ground_material(s)?),
                        None => None,
                    },
                    patch_size: spec.patch_size,
                };
                let Some(scene) = self.scene.as_mut() else { return Ok(()) };
                let id = scene.create_ground(&settings).map_err(|e| format!("a ground could not be made: {e}"))?;
                self.grounds.insert(handle, id);
                shared.mark_ready(handle);
            }
            SceneCommand::GroundUse(h) => {
                let id = match h {
                    None => None,
                    Some(h) => Some(self.grounds.get(&h).copied().ok_or_else(|| "the ground to use does not exist (destroyed, or its creation failed)".to_string())?),
                };
                if let Some(scene) = self.scene.as_mut() {
                    scene.use_ground(id);
                    // The application chose: the session's default ground is not needed again.
                    if let Some(d) = self.default_ground.take() {
                        scene.destroy_ground(d);
                    }
                }
            }
            SceneCommand::ToneMapping { operator, exposure, hdr } => {
                self.tone_exposure = exposure;
                let l = self.lighting;
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_tone_mapping(operator);
                    scene.set_hdr(hdr);
                    scene.set_lighting(g::Lighting { exposure: l.exposure * exposure, ..l });
                }
            }
            SceneCommand::Quality { quality, hidden_area_mask } => {
                self.hidden_area_mask = hidden_area_mask;
                if let Some(scene) = self.scene.as_mut() {
                    scene.set_quality(quality);
                    for eye in 0..2 {
                        match (&self.masks, hidden_area_mask) {
                            (Some(m), true) => scene.set_eye_mask(eye, &m[eye]),
                            _ => scene.set_eye_mask(eye, &[]),
                        }
                    }
                }
            }
            SceneCommand::Vignette(v) => self.vignette = v.clamp(0.0, 1.0),
        }
        Ok(())
    }

    /// The scene instance that draws model instance `h` (its own, or its LOD's for the first
    /// level's instance).
    fn drawn_id(&self, h: Handle) -> Option<g::InstanceId> {
        let inst = self.instances.get(&h)?;
        match inst.lod {
            None => inst.id,
            Some(lod) => {
                let l = self.lods.get(&lod)?;
                let first = l.levels.first()?.0.first()?;
                if *first == h { l.made.map(|m| m.1) } else { None }
            }
        }
    }

    /// Makes the scene objects of level-of-detail instances whose models are all ready.
    fn make_lods(&mut self, shared: &Shared) {
        let Some(scene) = self.scene.as_mut() else { return };
        let mut made = Vec::new();
        for (&handle, lod) in self.lods.iter_mut() {
            if lod.made.is_some() || lod.levels.is_empty() {
                continue;
            }
            let mut levels = Vec::new();
            let mut ready = true;
            for (instances, distance) in &lod.levels {
                let Some(first) = instances.first() else {
                    ready = false;
                    break;
                };
                let Some(model) = self.instances.get(first).map(|i| i.model) else {
                    ready = false;
                    break;
                };
                match self.models.get(&model) {
                    Some(&id) if self.ready_models.contains(&model) => levels.push(g::LodLevel { model: id, max_distance: *distance }),
                    _ => {
                        ready = false;
                        break;
                    }
                }
            }
            if !ready {
                continue;
            }
            let mut key: Vec<u64> = levels.iter().flat_map(|l| [l.model.to_bits(), u64::from(l.max_distance.to_bits())]).collect();
            key.push(u64::from(lod.hysteresis.to_bits()));
            key.push(u64::from(lod.fade_band.to_bits()));
            let model = match self.lod_models.get(&key) {
                Some(&m) => m,
                None => match scene.create_lod_model_faded(&levels, lod.hysteresis, lod.fade_band) {
                    Ok(m) => {
                        self.lod_models.insert(key, m);
                        m
                    }
                    Err(e) => {
                        self.errors.push(format!("a level-of-detail instance could not be made: {e}"));
                        continue;
                    }
                },
            };
            let id = scene.create_instance(model, lod.world);
            scene.set_instance_never_cull(id, lod.never_cull);
            lod.made = Some((model, id));
            made.push((handle, id));
        }
        for (lod, id) in made {
            self.instance_handles.insert(id, lod);
            // The first level's instance stands for the whole: its look and visibility now.
            let first = self.lods.get(&lod).and_then(|l| l.levels.first()).and_then(|l| l.0.first()).copied();
            if let Some(first) = first
                && let Some(inst) = self.instances.get(&first)
                && let Some(scene) = self.scene.as_mut()
            {
                scene.set_instance_look(id, inst.look);
                scene.set_instance_emissive_strength(id, inst.emissive_strength);
                scene.set_instance_visible(id, inst.flags & instance_flags::VISIBLE != 0);
                scene.set_instance_shadows(id, inst.flags & instance_flags::CASTS_SHADOWS != 0, inst.flags & instance_flags::RECEIVES_SHADOWS != 0);
                if inst.flags & instance_flags::NEVER_CULL != 0 {
                    scene.set_instance_never_cull(id, true);
                }
                self.instance_handles.insert(id, first);
            }
            let _ = shared;
        }
    }

    /// Destroys whatever `h` names (the update stage). True when it named something here.
    pub fn destroy(&mut self, h: Handle) -> bool {
        let scene = self.scene.as_mut();
        match h.kind() {
            Some(HandleKind::Texture) => {
                if let (Some(id), Some(scene)) = (self.textures.remove(&h), scene) {
                    scene.destroy_texture(id);
                }
            }
            Some(HandleKind::Mesh) => {
                if let (Some(id), Some(scene)) = (self.meshes.remove(&h), scene) {
                    scene.destroy_mesh(id);
                }
            }
            Some(HandleKind::Material) => {
                if let (Some(id), Some(scene)) = (self.materials.remove(&h), scene) {
                    scene.destroy_material(id);
                }
            }
            Some(HandleKind::MeshInstance) => {
                if let Some(e) = self.mesh_instances.remove(&h)
                    && let (Some(id), Some(scene)) = (e.id, scene)
                {
                    scene.destroy_mesh_instance(id);
                }
            }
            Some(HandleKind::Model) => {
                self.ready_models.remove(&h);
                if let Some(id) = self.models.remove(&h) {
                    self.model_handles.remove(&id);
                    if let Some(scene) = scene {
                        scene.remove_model(id);
                    }
                    // Its instances went with it.
                    for inst in self.instances.values_mut().filter(|i| i.model == h) {
                        if let Some(id) = inst.id.take() {
                            self.instance_handles.remove(&id);
                        }
                    }
                }
            }
            Some(HandleKind::ModelInstance) => {
                if let Some(inst) = self.instances.remove(&h)
                    && let Some(id) = inst.id
                {
                    self.instance_handles.remove(&id);
                    if let Some(scene) = scene {
                        scene.destroy_instance(id);
                    }
                }
                self.bounds_dirty.remove(&h);
            }
            Some(HandleKind::Lod) => {
                if let Some(lod) = self.lods.remove(&h) {
                    if let Some((_, id)) = lod.made {
                        self.instance_handles.remove(&id);
                        if let Some(scene) = scene {
                            scene.destroy_instance(id);
                        }
                    }
                    for (instances, _) in &lod.levels {
                        for i in instances {
                            if let Some(inst) = self.instances.get_mut(i) {
                                inst.lod = None;
                            }
                        }
                    }
                }
            }
            Some(HandleKind::Ground) => {
                if let (Some(id), Some(scene)) = (self.grounds.remove(&h), scene) {
                    scene.destroy_ground(id);
                }
            }
            Some(HandleKind::Environment | HandleKind::GlowLayer | HandleKind::ParticleSystem | HandleKind::WaveField | HandleKind::WaterSurface | HandleKind::WaterMask) => return self.destroy_effect(h),
            _ => return false,
        }
        true
    }

    /// Moves anchored instances with the head and hands (each update, after the commands).
    pub fn follow_anchors(&mut self, anchors: &[Option<Mat4>; 3]) {
        let Some(scene) = self.scene.as_mut() else { return };
        for e in self.mesh_instances.values() {
            if e.anchor == InstanceAnchor::World {
                continue;
            }
            if let Some(id) = e.id {
                match anchor_world(e.anchor, anchors) {
                    Some(a) => {
                        scene.set_mesh_instance_world(id, a * e.world);
                        scene.set_mesh_instance_visible(id, e.visible);
                    }
                    None => {
                        scene.set_mesh_instance_visible(id, false);
                    }
                }
            }
        }
        let anchored: Vec<Handle> = self.instances.iter().filter(|(_, i)| i.anchor != InstanceAnchor::World && i.lod.is_none()).map(|(h, _)| *h).collect();
        for h in anchored {
            let inst = &self.instances[&h];
            if let Some(id) = inst.id {
                match anchor_world(inst.anchor, anchors) {
                    Some(a) => {
                        scene.set_instance_world(id, a * inst.world);
                        scene.set_instance_visible(id, inst.flags & instance_flags::VISIBLE != 0);
                    }
                    None => {
                        scene.set_instance_visible(id, false);
                    }
                }
            }
            self.bounds_dirty.insert(h);
        }
    }

    /// Before the frame's `prepare`: models that became ready since the last frame (their
    /// events, waiting commands replayed, LODs made), and the errors met while applying.
    pub fn before_prepare(&mut self, shared: &Shared, anchors: &[Option<Mat4>; 3]) {
        for e in std::mem::take(&mut self.errors) {
            let (frame, time) = shared.clock();
            shared.events.push(Event::new(EventKind::GraphicsError, frame, time).text(&e));
        }
        for inst in self.instances.values_mut() {
            if inst.fresh {
                inst.fresh = false;
                inst.history.clear();
            }
        }
        let Some(scene) = self.scene.as_mut() else { return };
        // Readiness is known from prepare's poll; ask the scene directly so that a model ready
        // now has its waiting commands replayed before this frame is drawn.
        let newly: Vec<Handle> = self.models.iter().filter(|(h, id)| !self.ready_models.contains(*h) && scene.model_is_ready(**id)).map(|(h, _)| *h).collect();
        if !newly.is_empty() {
            for h in &newly {
                self.ready_models.insert(*h);
            }
            self.make_lods(shared);
        }
        let waiting: Vec<Handle> = self.instances.iter().filter(|(h, i)| !i.waiting.is_empty() && self.can_run(**h)).map(|(h, _)| *h).collect();
        for h in waiting {
            // Replay in order (the instance counts as ready only once its queue is empty).
            let commands = std::mem::take(&mut self.instances.get_mut(&h).expect("listed").waiting);
            for c in commands {
                if let Err(e) = self.apply_now(c, shared, anchors) {
                    self.error(e);
                }
            }
            self.bounds_dirty.insert(h);
        }
    }

    /// After the frame's `prepare`: the scene's events (models ready or failed, clips
    /// finished) and the published tables.
    pub fn after_prepare(&mut self, shared: &Shared, frame: u64) {
        let Some(scene) = self.scene.as_mut() else { return };
        let (_, time) = shared.clock();
        for e in scene.take_events() {
            match e {
                g::SceneEvent::ModelReady { model, result } => {
                    let Some(&h) = self.model_handles.get(&model) else { continue };
                    match result {
                        Ok(()) => shared.mark_ready(h),
                        Err(why) => shared.mark_failed(h, &why),
                    }
                }
                g::SceneEvent::ClipFinished { instance, state, clip } => {
                    let Some(&h) = self.instance_handles.get(&instance) else { continue };
                    shared.events.push(Event { handle: h.0, i0: state as i32, i1: clip as i32, ..Event::new(EventKind::ClipFinished, frame, time) });
                }
            }
        }
        let mut tables = Tables { frame, stats: scene.stats(), ..Tables::default() };
        for (&h, inst) in self.instances.iter_mut() {
            let id = match inst.lod {
                None => inst.id,
                Some(lod) => self.lods.get(&lod).and_then(|l| if l.levels.first().and_then(|f| f.0.first()) == Some(&h) { l.made.map(|m| m.1) } else { None }),
            };
            let Some(id) = id else { continue };
            if inst.animated
                && let Some(player) = scene.animation(id)
            {
                let states = player
                    .states()
                    .map(|s| {
                        let mut flags = 0;
                        if s.is_active() {
                            flags |= 1;
                        }
                        if s.is_fading() {
                            flags |= 2;
                        }
                        if s.is_finished() {
                            flags |= 4;
                        }
                        if s.finished_this_update() {
                            flags |= 8;
                        }
                        if s.looped_this_update() {
                            flags |= 16;
                        }
                        if s.paused {
                            flags |= 32;
                        }
                        AnimStateOut { state_id: s.id(), clip: s.clip_index() as i32, layer: s.layer(), flags, time: s.time(), normalized_time: s.normalized_time(), weight: s.weight(), speed: s.speed, loop_count: s.loop_count() }
                    })
                    .collect();
                tables.anim.insert(h, states);
            }
            if inst.flags & instance_flags::PUBLISH_POSE != 0 {
                let locals = scene.local_transforms(id).unwrap_or_default();
                let worlds = (0..locals.len()).map(|n| scene.node_world_matrix(id, n).unwrap_or(Mat4::IDENTITY)).collect();
                inst.pose_version += 1;
                tables.poses.insert(h, PoseOut { node_worlds: worlds, node_locals: locals, version: inst.pose_version });
            }
        }
        // Bounds: carried over, refreshed for the instances that moved or became ready.
        let mut bounds = std::mem::take(&mut shared.tables.lock().unwrap_or_else(|e| e.into_inner()).bounds);
        bounds.retain(|h, _| self.instances.contains_key(h));
        let dirty: Vec<Handle> = self.bounds_dirty.drain().collect();
        for h in dirty {
            let id = self.instances.get(&h).and_then(|i| if i.lod.is_none() { i.id } else { None });
            match id.and_then(|id| scene.instance_bounds(id)) {
                Some(b) if !b.is_empty() => {
                    bounds.insert(h, (b.min, b.max));
                }
                _ => {
                    // Not known yet (its model is loading): try again next frame.
                    if self.instances.get(&h).is_some_and(|i| i.id.is_some() && !self.ready_models.contains(&i.model)) {
                        self.bounds_dirty.insert(h);
                    }
                }
            }
        }
        tables.bounds = bounds;
        for (&h, lod) in &self.lods {
            let state = lod.made.and_then(|(_, id)| scene.lod_state(id)).unwrap_or_default();
            tables.lod.insert(h, state);
        }
        tables.water = scene.water_stats();
        tables.effects = self.effect_states();
        tables.environments = self.effects.environment_info.clone();
        *shared.tables.lock().unwrap_or_else(|e| e.into_inner()) = tables;
    }

    /// Mesh instances alive (statistics).
    pub fn mesh_instance_count(&self) -> usize {
        self.mesh_instances.len()
    }
}
