//! # codebrix-hmd-graphics
//!
//! The retained 3D scene of a VR session, drawn for two eyes: [`Scene`].
//!
//! - **Meshes** the application builds ([`MeshData`], [`MeshShapes`]) with lit materials
//!   ([`LitMaterial`]: Blinn-Phong, base colour and texture, alpha modes), placed as mesh
//!   instances (placeholder boxes, markers).
//! - **Models** that arrive as CBMD model-data blobs ([`cbmd`]; glTF is parsed and images are
//!   decoded on the managed side, never here) and become [`ModelData`]: metallic-roughness PBR
//!   (base colour, normal, occlusion/roughness/metallic and emissive textures; alpha mask with
//!   coverage-keeping mip chains and alpha-to-coverage under MSAA; alpha blend sorted far to
//!   near; double-sided; unlit; foliage lit as thin leaves), node animation and GPU skinning,
//!   instancing by distance band, culling against both eyes, levels of detail with hysteresis,
//!   draw and animation distances, and paced uploads on a loading thread.
//! - **Animation**: an [`AnimationPlayer`] per instance (play, cross-fade, blend, stop, speed,
//!   pause, layers, loop modes, fades; clip-finished events), advanced by the scene time every
//!   frame on the native side.
//! - **Environment**: a sun and hemisphere ambient ([`Lighting`]), a sky gradient
//!   ([`SkySettings`]), distance fog ([`Fog`]), a fade over the whole view ([`FadeSettings`]), a
//!   ground of one or two tiled materials in patches (finite or endless, [`GroundSettings`]),
//!   quality settings ([`QualitySettings`]) and a hidden-area mask per eye ([`hidden_area_mask`]).
//! - **Effects and pictures**: glow layers, GPU particle systems ([`ParticleSystemOptions`],
//!   one compute step per frame, drawn facing each eye), animated textures
//!   ([`AnimatedTextureOptions`]: ordinary texture ids whose picture follows the scene time) and
//!   sprite canvases ([`SpriteList`] drawn into a texture a panel or a material shows, only when
//!   it changes).
//! - **Water**: wave fields simulated on the GPU, open-water waves and water surfaces
//!   ([`WaterSurface`]) drawn from each eye's own capture of the scene behind them.
//! - **Single-pass stereo** ([`MultiviewMode`], [`Scene::render_eyes`]): both eyes in one
//!   multiview pass where the device offers it and it was measured faster.
//!
//! ## How the runtime uses it
//!
//! ```no_run
//! use codebrix_hmd_graphics::{EyeCamera, Scene, SceneOptions, MeshShapes, LitMaterial, Color4};
//! use codebrix_hmd_graphics::glam::{Mat4, Vec3};
//! # fn frame(gpu: &codebrix_hmd_gpu::GpuContext, eyes: [EyeCamera; 2], views: [&wgpu::TextureView; 2]) -> Result<(), codebrix_hmd_graphics::GraphicsError> {
//! let mut scene = Scene::new(gpu, SceneOptions::default());
//! let cube = scene.create_mesh(&MeshShapes::cube(1.0, None))?;
//! let red = scene.create_material(&LitMaterial::new(Color4::RED))?;
//! scene.create_mesh_instance(cube, red, Mat4::from_translation(Vec3::new(0.0, 1.0, -3.0)));
//! // Every frame:
//! scene.prepare(1.25, &eyes);
//! let mut encoder = gpu.device().create_command_encoder(&Default::default());
//! scene.render_eye(&mut encoder, 0, views[0], (1008, 1120), None);
//! scene.render_eye(&mut encoder, 1, views[1], (1008, 1120), None);
//! gpu.queue().submit([encoder.finish()]);
//! # Ok(()) }
//! ```
//!
//! ## Where it sits
//!
//! This crate knows nothing about the headset, its tracking or its display. The application's
//! scene commands come through the C interface (`codebrix-hmd`) to the session layer
//! (`codebrix-hmd-session`), whose scene bridge owns one [`Scene`] on the GPU device the runtime
//! opened (`codebrix-hmd-gpu`'s `GpuContext`), applies the commands on the render thread and
//! keeps the map from session handles to this crate's ids ([`TextureId`], [`ModelId`], ...). Each
//! frame the runtime hands the scene the two eye cameras ([`EyeCamera`]: view and projection from
//! the tracked head pose and the headset's calibrated optics) and the eye textures to draw into;
//! the session then draws the application's panels and the runtime's own overlays over the
//! scene's depth, and the display crate applies the lens correction afterwards.
//!
//! What it deliberately does NOT do: parse glTF or decode images (the managed side does both
//! and sends CBMD blobs and RGBA pixels); lay out text or draw 2D panels (`codebrix-hmd-gpu`'s
//! text and `codebrix-hmd-animation` draw those into textures the scene shows); own a clock (the
//! scene time is the caller's, so a paused or seeked session pauses or seeks the scene); or
//! correct for the lenses (the display does that after the eyes are drawn).
//!
//! ## The modules, in reading order
//!
//! ```text
//! settings, color4, bounds, ids, error   the plain types of the interface, resource ids
//! scene                                  Scene: the whole interface and the frame
//! cbmd, data                             the model-data blob's reader; models on the CPU
//! textures                               textures from decoded pixels (mips made on the CPU)
//! render (models, gpu, uploader,         the model renderer, the ground and sky, paced
//!         shadows, post, multiview)      uploads, shadows, the HDR path, single-pass stereo
//! meshes                                 application-built meshes and lit materials
//! animation                              the animation player, channel sampling, poses
//! lighting, environment                  local lights; baked environments (image-based light)
//! mask                                   the hidden-area mask of each eye
//! effects, images, sprites               glows and particles; animated textures; sprite canvases
//! water                                  wave fields, open-water waves, water surfaces
//! ```
//!
//! ## Stereo and cost
//!
//! Everything that does not depend on the eye happens once per frame in [`Scene::prepare`]; an
//! eye pass only binds that eye's uniforms and replays the same draws (two passes, one per eye).
//! A feature that is not used costs nothing: pipelines are made on first use, and nothing is
//! uploaded or drawn for resources that do not exist.
//!
//! ## Conventions
//!
//! World space: right-handed, metres, +Y up. Matrices: glam, column vectors (`a * b` applies `b`
//! first). Light and material colours: linear RGB; 8-bit textures: sRGB-encoded colour or linear
//! data as their options say, straight alpha. Depth: 0 near, 1 far.
//!
//! ## Where it comes from
//!
//! The model renderer is the one measured to hold 90 Hz in the forest game on the development
//! GPU (two eye passes, instancing by distance band, packed vertices); the model types, the CBMD
//! reader, the animation player, the mesh types and the colour type are those of the browser
//! graphics crate of CodeBrix.WebPlatform.WebGpu, made for wgpu 29.0.3 on native Vulkan and for
//! two eyes. What differs is said where it differs.

#![warn(missing_docs)]

mod animation;
mod bounds;
pub mod cbmd;
mod color4;
mod data;
mod effects;
mod environment;
mod error;
mod ids;
mod images;
mod lighting;
mod mask;
mod meshes;
mod render;
mod scene;
mod settings;
mod sprites;
mod textures;
mod water;

pub use animation::{AnimationLoopMode, AnimationPlayer, AnimationState, PlayOptions, Pose};
pub use bounds::{Aabb, Frustum};
pub use color4::Color4;
pub use data::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, MipLevel, ModelAnimation, ModelAnimationChannel, ModelData, ModelMaterial, ModelMesh, ModelMorphTarget, ModelNode, ModelPrimitive, ModelSkin, ModelSkinVertex, ModelTextureKind, ModelTextureSlot, ModelVertex, NodeTransform, SamplerInfo, TextureData};
pub use error::GraphicsError;
pub use environment::{EnvironmentInfo, EnvironmentOptions, FloatImage, ImageLighting, ProceduralSkyOptions, Skybox};
pub use effects::{Glow, GlowBlend, GlowFacing, GlowLayerOptions, GlowNearFade, GlowPulse};
pub use effects::{EmitterShape, MAX_PARTICLE_CAPACITY, MAX_PARTICLE_EMITTERS, ParticleEmitter, ParticleSettings, ParticleStretch, ParticleSystemInfo, ParticleSystemOptions};
pub use ids::{EnvironmentId, GlowLayerId, GroundId, InstanceId, MaterialId, MeshId, MeshInstanceId, ModelId, TextureId};
pub use ids::{ParticleSystemId, SpriteCanvasId, WaterSurfaceId};
pub use images::{AnimatedTextureInfo, AnimatedTextureOptions};
pub use sprites::{BlendPreset, CircleOptions, RectangleF, SpriteCanvasOptions, SpriteList};
pub use lighting::{DirectionalLight, LocalLight, MAX_LOCAL_LIGHTS, MAX_SHADOWED_SPOTLIGHTS, PointLight, SpotLight};
pub use mask::{hidden_area_mask, mask_coverage};
pub use meshes::{LitAlphaMode, LitMaterial, MeshData, MeshShapes, MeshVertex};
pub use render::{AnimationInfo, BloomSettings, ModelInfo, ShadowSettings, UploadPace};
pub use render::MultiviewMode;
pub use scene::{AnimationStateSnapshot, RayHit, RayTarget, Scene, SceneEvent, SceneOptions};
pub use scene::{MULTIVIEW_AUTO_OFF_TRIANGLES, MULTIVIEW_AUTO_ON_TRIANGLES};
pub use settings::{WaterStats};
pub use settings::{EyeCamera, FadeSettings, Fog, FrameStats, GroundMaterial, GroundSettings, InstanceLook, Lighting, LodLevel, LodState, QualitySettings, SkyMode, SkySettings, ToneMapOperator};
pub use textures::{PixelRect, PreparedTexture, TextureOptions};
pub use water::{CpuWaveField, GerstnerWave, GerstnerWaveRecord, MAX_WAVE_DROPS_PER_UPDATE, MAX_WAVE_WAKES, OpenWaterWaves, WAVE_GRID_RANGE, WaterCaustics, WaterCoverage, WaterDetail, WaterField, WaterFieldSource, WaterLook, WaterMask, WaterMaskId, WaterMaskSource, WaterSheen, WaterSurface, WaveDrop, WaveEdge, WaveFieldId, WaveFieldInfo, WaveFieldOptions, WaveMask, WaveRain, WaveStir, WaveWake};

/// The maths crate of the public interface (the workspace's glam), re-exported.
pub use glam;
/// The wgpu crate of the public interface (exactly 29.0.3), re-exported.
pub use wgpu;
