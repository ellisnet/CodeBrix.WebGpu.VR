//! The scene's WATER RENDERER: its wave fields, water masks and water surfaces, the per-eye
//! scene capture and the surface draw - the browser `WaterRenderer` and `SceneCapture` made for
//! two eyes.
//!
//! THE FRAME (each eye, [`crate::Scene::render_eye`]; nothing of this runs while the scene has no
//! water surface):
//! ```text
//! pass A (clear): the mask, opaque models and meshes, the ground, the sky; colour and depth stored
//! capture: ONE full-screen pass copying the colour as resolved and the depth (sample 0) of the
//!          frame's viewport into the capture textures (two outputs)
//! pass B (load colour and depth): the water surfaces, then blended models and meshes, glows,
//!          particles, the fade; resolved into the eye texture
//! ```
//! STEREO: the refraction and the screen-space reflection read the scene behind the water AS
//! THIS EYE SEES IT, so the capture is made per eye - two captures a frame, into the same capture
//! textures one after the other (the GPU runs the left eye's pass B before the right eye's capture
//! overwrites them). The surface's uniforms are written per eye (view-projection, its inverse, the
//! eye's position); everything else of the look is the same for both. Water forces the frame into
//! two passes (no multiview: one capture cannot serve both eyes).
//!
//! WHAT DIFFERS FROM THE BROWSER VERSION, and why:
//! - The capture is ONE render pass with two colour outputs that reads the target through its view
//!   (`textureLoad`) instead of a texture copy plus a depth pass: an eye target is a LAYER view of
//!   the display's 2-layer texture, and a view does not tell which layer it is (a copy needs it).
//!   The eye texture must therefore allow sampling (`TEXTURE_BINDING`; the display's does).
//! - The capture covers the frame's viewport only (dynamic render scale): the shader's
//!   `viewport` is the viewport's size, and the capture is that size.
//! - The sun's shadow on the water uses the scene's own cascades (render/shadows.rs): the shadow
//!   map array (one layer per cascade), each cascade chosen by the distance from the point between
//!   the eyes as the model shader chooses it (one line of the surface shader changed: the
//!   browser picks by depth along the camera's view axis), no blend band, no depth bias (the
//!   scene's casters are drawn with a slope-scaled bias), the normal offset of each cascade.
//! - The light: the scene's sun and its ambient hemisphere; the water's environment is the image
//!   light's prefiltered cube when an environment lights the scene, or the water's own reflection
//!   environment ([`crate::Scene::set_water_reflection_environment`]).
//! - Wave fields step by the scene time's advance (their compute passes are recorded with the
//!   frame's work before the eye passes).
//! - TONE: on the HDR path the water is tone-mapped with everything else by the post pass; on the
//!   ordinary path (the shaders write tone-mapped colour into the sRGB eye texture) the water
//!   writes its colour without a tone curve, as the browser version does on an 8-bit target: the
//!   refracted scene keeps its tone, the water's own light terms do not.

use std::sync::Arc;

use glam::{Vec2, Vec3, Vec4};

use crate::error::GraphicsError;
use crate::ids::{Slots, TextureId, WaterSurfaceId};
use crate::render::gpu::GpuTexture;
use crate::settings::{EyeCamera, Lighting};
use crate::water::open_water_waves::OpenWaterWaves;
use crate::water::water_ids::{WaterMaskId, WaveFieldId};
use crate::water::water_mask::WaterMaskSource;
use crate::water::water_math::{DepthRead, WATER_SLOT_SIZE, capture_plan, WATER_UNIFORM_SIZE, WaterUniforms, caustic_flow, caustic_phases, detail_phases_flowing, detail_waves, sheen_flow_rate, sheen_phases_flowing};
use crate::water::water_surface::{WaterFieldSource, WaterSurface};
use crate::water::wave_field::{WaveField, WaveFieldOptions};

/// The byte offset of `viewport` in the surface's uniforms (after two matrices and `camera`).
const VIEWPORT_OFFSET: u64 = 2 * 64 + 16;
const _: () = assert!(std::mem::offset_of!(WaterUniforms, viewport) == VIEWPORT_OFFSET as usize);

/// The capture's depth copy: one f32 per pixel, renderable, read with `textureLoad`.
const DEPTH_COPY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The capture shader: a full-screen triangle; per pixel the target's colour and its depth
/// (`DEPTH` is `texture_depth_2d` or, for a multisampled depth, `texture_depth_multisampled_2d`
/// read at sample 0), written to the colour copy and the depth copy.
fn capture_source(multisampled: bool) -> String {
    let depth = if multisampled { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
    format!(
        "@group(0) @binding(0) var scene_color: texture_2d<f32>;\n@group(0) @binding(1) var scene_depth: {depth};\n\
         struct Copies {{ @location(0) color: vec4<f32>, @location(1) depth: vec4<f32> }};\n\
         @vertex fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {{\n\
         \x20   let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));\n\
         \x20   return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);\n}}\n\
         @fragment fn fs_main(@builtin(position) position: vec4<f32>) -> Copies {{\n\
         \x20   let pixel = vec2<i32>(position.xy);\n\
         \x20   return Copies(textureLoad(scene_color, pixel, 0), vec4<f32>(textureLoad(scene_depth, pixel, 0), 0.0, 0.0, 1.0));\n}}\n"
    )
}

/// The surface shader: the browser's body with the cascaded sun map, its cascade chosen by the
/// distance from the shadows' origin (the scene's rule; see the module documentation).
pub(crate) fn surface_source() -> String {
    let source = crate::water::SURFACE_CASCADED.to_string();
    let browser = "cascade_pick(dot(world - water.camera.xyz, water.sun_view.xyz), cascades)";
    assert!(source.contains(browser), "the surface shader picks its cascade as expected");
    source.replace(browser, "cascade_pick(length(world - water.sun_view.xyz), cascades)")
}

/// The capture textures of one viewport size and colour format.
struct Copies {
    size: (u32, u32),
    format: wgpu::TextureFormat,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// The water's group 1 (the copies and the sampler).
    group: wgpu::BindGroup,
}

/// One surface's packing this frame: its uniforms' slot of the left eye (the right eye's follows)
/// and its scene group.
struct Prepared {
    slot: u64,
    masked: bool,
    scene_group: wgpu::BindGroup,
    vertices: u32,
}

/// The water of a scene (made with its first wave field, mask or surface).
pub(crate) struct WaterRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub(crate) fields: Slots<WaveFieldId, WaveField>,
    pub(crate) masks: Slots<WaterMaskId, Arc<GpuTexture>>,
    pub(crate) surfaces: Slots<WaterSurfaceId, WaterSurface>,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
    /// How the capture reads the scene's depth, or why the scene's targets cannot have water
    /// (a depth format other than Depth32Float, a sample count other than 1 or 4): then no
    /// surface is drawn.
    plan: Result<DepthRead, GraphicsError>,
    module: Option<wgpu::ShaderModule>,
    uniform_layout: wgpu::BindGroupLayout,
    capture_layout: wgpu::BindGroupLayout,
    scene_layout: wgpu::BindGroupLayout,
    masked_scene_layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    /// (target format, masked) -> pipeline.
    pipelines: Vec<((wgpu::TextureFormat, bool), wgpu::RenderPipeline)>,
    /// The capture: its layout and pipelines by (colour format, multisampled depth).
    copy_layouts: [wgpu::BindGroupLayout; 2],
    copy_pipelines: Vec<((wgpu::TextureFormat, bool), wgpu::RenderPipeline)>,
    copies: Option<Copies>,
    uniforms: wgpu::Buffer,
    uniform_group: wgpu::BindGroup,
    capacity: u64,
    linear_sampler: wgpu::Sampler,
    placeholder_cube: wgpu::TextureView,
    placeholder_field: wgpu::TextureView,
    /// The cube the water reflects (its prefiltered view and last mip level), set by the scene.
    pub(crate) reflection: Option<(wgpu::TextureView, f32, f32, f32)>,
    prepared: Vec<Prepared>,
    /// The last capture's viewport, pixels (statistics).
    capture_size: (u32, u32),
    /// The local lights the last prepared surface's highlights use (statistics).
    local_lights: u32,
    shadow_group: Option<wgpu::BindGroup>,
    /// The scene time of the last frame (the open-water waves and the ripples are functions of it).
    time: f64,
}

fn layout_entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

fn texture_type(sample_type: wgpu::TextureSampleType, dimension: wgpu::TextureViewDimension, multisampled: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type, view_dimension: dimension, multisampled }
}

impl WaterRenderer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, depth_format: wgpu::TextureFormat, sample_count: u32) -> WaterRenderer {
        let (both, fragment) = (wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::ShaderStages::FRAGMENT);
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let d2 = wgpu::TextureViewDimension::D2;
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
        let uniform_layout = layout("codebrix-hmd-graphics water uniforms", &[layout_entry(0, both, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(WATER_UNIFORM_SIZE) })]);
        let capture_layout = layout(
            "codebrix-hmd-graphics water capture",
            &[layout_entry(0, fragment, texture_type(float, d2, false)), layout_entry(1, fragment, texture_type(wgpu::TextureSampleType::Float { filterable: false }, d2, false)), layout_entry(2, both, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))],
        );
        let cube = layout_entry(0, fragment, texture_type(float, wgpu::TextureViewDimension::Cube, false));
        let field = layout_entry(1, both, texture_type(float, d2, false));
        let scene_layout = layout("codebrix-hmd-graphics water scene", &[cube, field]);
        let masked_scene_layout = layout("codebrix-hmd-graphics water scene masked", &[cube, field, layout_entry(2, fragment, texture_type(float, d2, false))]);
        let shadow_layout = layout(
            "codebrix-hmd-graphics water sun cascades",
            &[layout_entry(0, fragment, texture_type(wgpu::TextureSampleType::Depth, wgpu::TextureViewDimension::D2Array, false)), layout_entry(1, fragment, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison))],
        );
        let copy_layouts = [false, true].map(|multisampled| {
            layout("codebrix-hmd-graphics water copy", &[layout_entry(0, fragment, texture_type(wgpu::TextureSampleType::Float { filterable: false }, d2, false)), layout_entry(1, fragment, texture_type(wgpu::TextureSampleType::Depth, d2, multisampled))])
        });
        let capacity = 4;
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics water uniforms"), size: capacity * WATER_SLOT_SIZE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let uniform_group = uniform_group(device, &uniform_layout, &uniforms);
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics water"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() });
        let cube_texture = device.create_texture(&wgpu::TextureDescriptor { label: Some("codebrix-hmd-graphics water environment placeholder"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 6 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
        let placeholder_cube = cube_texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() });
        // A flat field (a new texture reads 0): height, slopes and Laplacian all 0.
        let placeholder_field = device.create_texture(&wgpu::TextureDescriptor { label: Some("codebrix-hmd-graphics water field placeholder"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] }).create_view(&Default::default());
        WaterRenderer {
            device: device.clone(),
            queue: queue.clone(),
            fields: Slots::default(),
            masks: Slots::default(),
            surfaces: Slots::default(),
            plan: capture_plan(sample_count, Some(depth_format)),
            depth_format,
            sample_count,
            module: None,
            uniform_layout,
            capture_layout,
            scene_layout,
            masked_scene_layout,
            shadow_layout,
            pipelines: Vec::new(),
            copy_layouts,
            copy_pipelines: Vec::new(),
            copies: None,
            uniforms,
            uniform_group,
            capacity,
            linear_sampler,
            placeholder_cube,
            placeholder_field,
            reflection: None,
            prepared: Vec::new(),
            capture_size: (0, 0),
            local_lights: 0,
            shadow_group: None,
            time: 0.0,
        }
    }

    /// A wave field.
    pub(crate) fn create_field(&mut self, options: &WaveFieldOptions) -> Result<WaveFieldId, GraphicsError> {
        let field = WaveField::new(&self.device, &self.queue, options)?;
        Ok(self.fields.insert(field))
    }

    /// True when a visible surface is drawn this frame (the eye passes split around the capture).
    pub(crate) fn has_surfaces(&self) -> bool {
        self.surfaces.len() > 0 && self.plan.is_ok()
    }

    /// Why the scene's targets cannot draw water (None: they can).
    pub(crate) fn refusal(&self) -> Option<&GraphicsError> {
        self.plan.as_ref().err()
    }

    /// The frame's CPU half: every wave field planned from the scene time; every surface's
    /// uniforms for both eyes and its scene group. `lights` is the model renderer's light block
    /// (empty: none), `shadows` its shadow block (None: no shadows).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(&mut self, scene_time: f64, eyes: &[EyeCamera; 2], lighting: &Lighting, image_light: Option<(&wgpu::TextureView, f32, f32, f32)>, lights: &[f32], shadows: Option<&[f32]>, textures: &dyn Fn(TextureId) -> Option<wgpu::TextureView>) {
        self.time = scene_time;
        for (_, field) in self.fields.iter_mut() {
            field.prepare(scene_time);
        }
        self.prepared.clear();
        self.local_lights = 0;
        let surfaces: Vec<(WaterSurfaceId, WaterSurface)> = self.surfaces.iter().map(|(id, s)| (id, s.clone())).collect();
        let needed = (surfaces.len() * 2) as u64;
        if needed > self.capacity {
            self.capacity = needed.next_power_of_two();
            self.uniforms = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics water uniforms"), size: self.capacity * WATER_SLOT_SIZE, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.uniform_group = uniform_group(&self.device, &self.uniform_layout, &self.uniforms);
        }
        // The cube the water reads: its reflection environment, else the image light's.
        let reflection = self.reflection.clone();
        let cube = reflection.as_ref().map(|r| r.0.clone()).or_else(|| image_light.map(|i| i.0.clone())).unwrap_or_else(|| self.placeholder_cube.clone());
        for (index, (_, surface)) in surfaces.iter().enumerate() {
            if !(1..=WaterSurface::MAX_GRID).contains(&surface.grid) {
                continue;
            }
            let field_view = match surface.field.as_ref().map(|f| f.source) {
                Some(WaterFieldSource::WaveField(id)) => self.fields.get(id).map(|f| f.surface_view().clone()),
                Some(WaterFieldSource::Texture(id)) => textures(id),
                None => None,
            };
            let mask_view = match surface.mask.as_ref().map(|m| m.source) {
                Some(WaterMaskSource::Coverage(id)) => self.masks.get(id).map(|t| t.view.clone()),
                Some(WaterMaskSource::Texture(id)) => textures(id),
                None => None,
            };
            let field_view = field_view.unwrap_or_else(|| self.placeholder_field.clone());
            let masked = surface.mask.is_some() && mask_view.is_some();
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cube) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&field_view) }];
            if let (true, Some(mask)) = (masked, &mask_view) {
                entries.push(wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(mask) });
            }
            let scene_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics water scene"), layout: if masked { &self.masked_scene_layout } else { &self.scene_layout }, entries: &entries });
            let slot = index as u64 * 2;
            for (eye, camera) in eyes.iter().enumerate() {
                let u = pack_uniforms(camera, lighting, image_light.map(|i| (i.1, i.2, i.3)), reflection.as_ref().map(|r| (r.1, r.2, r.3)), masked, surface, scene_time, lights, shadows);
                self.queue.write_buffer(&self.uniforms, (slot + eye as u64) * WATER_SLOT_SIZE, bytemuck::bytes_of(&u));
            }
            self.prepared.push(Prepared { slot, masked, scene_group, vertices: 6 * surface.grid * surface.grid });
            self.local_lights = if surface.look.local_light_highlights && !lights.is_empty() { (lights[0] as u32).min(16) } else { 0 };
        }
    }

    /// True when a wave field has compute work this frame.
    pub(crate) fn has_work(&self) -> bool {
        self.fields.iter().any(|(_, f)| f.has_work())
    }

    /// Records every wave field's compute passes (`timestamps` at the first one's beginning).
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, mut timestamps: Option<wgpu::ComputePassTimestampWrites<'_>>) {
        for (_, field) in self.fields.iter_mut() {
            if field.has_work() {
                field.record(encoder, timestamps.take());
            }
        }
    }

    /// Makes the pipelines and the shadow group this frame's eye passes need (`format` the pass's
    /// colour format; `shadow_maps` the scene's map array and comparison sampler).
    pub(crate) fn ensure(&mut self, format: wgpu::TextureFormat, shadow_maps: (&wgpu::TextureView, &wgpu::Sampler)) {
        for masked in [false, true] {
            if self.prepared.iter().any(|p| p.masked == masked) && !self.pipelines.iter().any(|p| p.0 == (format, masked)) {
                let pipeline = self.surface_pipeline(format, masked);
                self.pipelines.push(((format, masked), pipeline));
            }
        }
        self.shadow_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics water sun cascades"),
            layout: &self.shadow_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(shadow_maps.0) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(shadow_maps.1) }],
        }));
    }

    fn surface_pipeline(&mut self, format: wgpu::TextureFormat, masked: bool) -> wgpu::RenderPipeline {
        let device = &self.device;
        let module = self.module.get_or_insert_with(|| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics water surface"), source: wgpu::ShaderSource::Wgsl(surface_source().into()) }));
        let scene_layout = if masked { &self.masked_scene_layout } else { &self.scene_layout };
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics water surface"), bind_group_layouts: &[Some(&self.uniform_layout), Some(&self.capture_layout), Some(scene_layout), Some(&self.shadow_layout)], immediate_size: 0 });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics water surface"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some(if masked { "fs_masked" } else { "fs_main" }), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            // Seen from above only (the eye must be above the water); both windings are drawn so a
            // turned or mirrored surface still shows.
            primitive: wgpu::PrimitiveState::default(),
            // The water hides what lies under it and is hidden by what is above it; it writes its
            // depth, so things drawn after it sort against it.
            depth_stencil: Some(wgpu::DepthStencilState { format: self.depth_format, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: self.sample_count, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: None,
            cache: None,
        })
    }

    /// Records eye `eye`'s capture: the colour of `color` (the eye's picture as resolved) and the
    /// depth of `depth` (sample 0 when multisampled) within `viewport`, into the capture textures.
    pub(crate) fn capture(&mut self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView, color_format: wgpu::TextureFormat, depth: &wgpu::TextureView, viewport: (u32, u32)) {
        let multisampled = matches!(self.plan, Ok(DepthRead::Multisampled));
        if self.copies.as_ref().is_none_or(|c| c.size != viewport || c.format != color_format) {
            let make = |format: wgpu::TextureFormat, label: &str| {
                self.device
                    .create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: viewport.0, height: viewport.1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] })
                    .create_view(&Default::default())
            };
            let color = make(color_format, "codebrix-hmd-graphics water scene colour");
            let depth = make(DEPTH_COPY_FORMAT, "codebrix-hmd-graphics water scene depth");
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("codebrix-hmd-graphics water capture"),
                layout: &self.capture_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&color) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&depth) }, wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.linear_sampler) }],
            });
            self.copies = Some(Copies { size: viewport, format: color_format, color, depth, group });
        }
        if !self.copy_pipelines.iter().any(|p| p.0 == (color_format, multisampled)) {
            let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics water copy"), source: wgpu::ShaderSource::Wgsl(capture_source(multisampled).into()) });
            let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics water copy"), bind_group_layouts: &[Some(&self.copy_layouts[usize::from(multisampled)])], immediate_size: 0 });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("codebrix-hmd-graphics water copy"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(color_format.into()), Some(DEPTH_COPY_FORMAT.into())] }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            self.copy_pipelines.push(((color_format, multisampled), pipeline));
        }
        // The shader's pixel arithmetic is against the pass's viewport: written into every
        // surface's uniforms of both eyes (the same size for both eyes of a frame).
        self.capture_size = viewport;
        let (w, h) = (viewport.0.max(1) as f32, viewport.1.max(1) as f32);
        let size = Vec4::new(w, h, 1.0 / w, 1.0 / h);
        for p in &self.prepared {
            for eye in 0..2 {
                self.queue.write_buffer(&self.uniforms, (p.slot + eye) * WATER_SLOT_SIZE + VIEWPORT_OFFSET, bytemuck::bytes_of(&size));
            }
        }
        let pipeline = &self.copy_pipelines.iter().find(|p| p.0 == (color_format, multisampled)).expect("made above").1;
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics water copy"),
            layout: &self.copy_layouts[usize::from(multisampled)],
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(color) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(depth) }],
        });
        let copies = self.copies.as_ref().expect("made above");
        let attachment = |view| Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }), store: wgpu::StoreOp::Store } });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-graphics water capture"),
            color_attachments: &[attachment(&copies.color), attachment(&copies.depth)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draws every surface into eye `eye`'s second pass (after its capture).
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize, format: wgpu::TextureFormat) {
        let (Some(copies), Some(shadow_group)) = (&self.copies, &self.shadow_group) else {
            return;
        };
        pass.set_bind_group(1, &copies.group, &[]);
        pass.set_bind_group(3, shadow_group, &[]);
        for p in &self.prepared {
            let Some(pipeline) = self.pipelines.iter().find(|k| k.0 == (format, p.masked)) else {
                continue;
            };
            pass.set_pipeline(&pipeline.1);
            pass.set_bind_group(0, &self.uniform_group, &[((p.slot + eye.min(1) as u64) * WATER_SLOT_SIZE) as u32]);
            pass.set_bind_group(2, &p.scene_group, &[]);
            pass.draw(0..p.vertices, 0..1);
        }
    }

    /// The surfaces drawn per eye last frame.
    pub(crate) fn drawn(&self) -> usize {
        self.prepared.len()
    }

    /// The last capture's viewport in pixels.
    pub(crate) fn capture_size(&self) -> (u32, u32) {
        self.capture_size
    }

    /// The local lights whose highlights the last surface drew.
    pub(crate) fn local_lights(&self) -> u32 {
        self.local_lights
    }

    /// The vertices of the surfaces drawn per eye last frame.
    pub(crate) fn drawn_vertices(&self) -> u64 {
        self.prepared.iter().map(|p| u64::from(p.vertices)).sum()
    }

}

fn uniform_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, uniforms: &wgpu::Buffer) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("codebrix-hmd-graphics water uniforms"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: uniforms, offset: 0, size: wgpu::BufferSize::new(WATER_UNIFORM_SIZE) }) }],
    })
}

/// One surface's uniforms for one eye (the browser's `pack_uniforms` on the scene's types):
/// `image` the image light (intensity, rotation, last mip) when an environment lights the scene,
/// `reflection` the water's reflection environment's (intensity, rotation, last mip), `lights`
/// the scene's light block (count vec4, then four vec4 per light; empty: none) and `shadows` the
/// scene's shadow block (render/shading.wgsl `Shadows`; None: no shadows).
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_uniforms(camera: &EyeCamera, lighting: &Lighting, image: Option<(f32, f32, f32)>, reflection: Option<(f32, f32, f32)>, masked: bool, surface: &WaterSurface, time: f64, lights: &[f32], shadows: Option<&[f32]>) -> WaterUniforms {
    let view_projection = camera.view_projection();
    let mut u = WaterUniforms { view_projection, inverse_view_projection: view_projection.inverse(), ..WaterUniforms::default() };
    u.camera = camera.position.extend(lighting.exposure);
    // The viewport (`viewport`) is written by the capture, which knows the pass's size.
    let sun_lit = lighting.sun_color.max_element() > 0.0;
    if sun_lit {
        u.key_direction = lighting.sun_direction.normalize_or(-Vec3::Y).extend(1.0);
        u.key_color = lighting.sun_color.extend(0.0);
    }
    u.environment = match (image, reflection) {
        // Under the image light the water's own light comes from the bound cube (the reflection
        // environment's when one is set, as the browser binds one cube).
        (Some((intensity, rotation, last)), None) => Vec4::new(1.0, intensity, last, rotation),
        (Some((_, _, _)), Some((intensity, rotation, last))) => Vec4::new(1.0, intensity, last, rotation),
        (None, _) => Vec4::ZERO,
    };
    u.ambient_sky = lighting.sky_ambient.extend(0.0);
    u.ambient_ground = lighting.ground_ambient.extend(0.0);
    u.ambient_up = lighting.up().extend(0.0);
    u.surface = surface.center.extend(surface.rotation);
    u.extent = Vec4::new(surface.size.x, surface.size.y, surface.grid.max(1) as f32, surface.grid_cell());
    match &surface.field {
        Some(field) => {
            u.field = Vec4::new(1.0, field.height_scale, if field.displace { 1.0 } else { 0.0 }, 0.0);
            u.field_extent = field.size.extend(0.0).extend(0.0);
        }
        None => u.field_extent = surface.size.extend(0.0).extend(0.0),
    }
    let look = &surface.look;
    u.absorption = look.absorption.extend(look.turbidity);
    u.scattering = look.scattering_color.extend(look.refraction);
    u.look = Vec4::new(look.reflectivity, look.roughness, look.sun_glint, look.soft_shore);
    // A flow that is not finite does not flow.
    let flow = if surface.flow.is_finite() { surface.flow } else { Vec2::ZERO };
    u.flow = Vec4::new(flow.x, flow.y, 0.0, 0.0);
    if let Some(caustics) = look.caustics {
        u.caustics = Vec4::new(caustics.strength.max(0.0), caustics.scale, caustics.focus, caustics.depth_fade);
        let (a, b) = caustic_phases(time, caustics.speed);
        let moved = caustic_flow(flow, caustics.scale, time);
        u.caustic_phase = Vec4::new(a, b, moved.shifts.x, moved.shifts.y);
        u.flow.z = moved.fraction.x;
        u.flow.w = moved.fraction.y;
        u.extra[1] = moved.cells[0] as u32;
        u.extra[2] = moved.cells[1] as u32;
    }
    let detail = &surface.detail;
    u.detail_waves = detail_waves(detail.strength, detail.wavelength, detail.seed);
    u.detail_phase = detail_phases_flowing(&u.detail_waves, detail.speed, flow, time);
    let sheen = &look.sheen;
    u.sheen = Vec4::new(sheen.strength.max(0.0), sheen.scale, sheen.slope_gain, sheen.height_gain);
    let (drift, band) = sheen_phases_flowing(time, sheen.drift, sheen_flow_rate(flow, sheen.scale));
    u.sheen_phase = Vec4::new(drift, band, 0.0, 0.0);
    // The sun's cascades of the scene (count, softness, normal offset in texels, 1 / size;
    // splits; origin; texel sizes; matrices).
    let cascades = shadows.map_or(0, |s| s[0] as u32).min(4);
    let shadowed = look.receives_shadows && sun_lit && cascades > 0;
    u.switches = [u32::from(look.screen_reflections), u32::from(look.local_light_highlights), u32::from(shadowed), 0];
    let waves = surface.open_waves.as_ref().map(|w| w.records(time)).unwrap_or_default();
    let wave_count = waves.len().min(OpenWaterWaves::MAX_WAVES);
    for (i, record) in waves.iter().take(wave_count).enumerate() {
        u.waves[i * 2] = record.direction;
        u.waves[i * 2 + 1] = record.motion;
    }
    let local_count = if look.local_light_highlights && !lights.is_empty() { (lights[0] as usize).min(16) } else { 0 };
    for i in 0..local_count * 4 {
        let at = 4 + i * 4;
        u.local_lights[i] = Vec4::new(lights[at], lights[at + 1], lights[at + 2], lights[at + 3]);
    }
    u.counts = [wave_count as u32, local_count as u32, 0, detail.seed];
    if let (true, Some(s)) = (shadowed, shadows) {
        let matrix = |c: usize| glam::Mat4::from_cols_slice(&s[16 + c * 16..32 + c * 16]);
        let (softness, offset_texels, texel) = (s[1], s[2], s[3]);
        u.counts[2] = softness.clamp(1.0, 3.0) as u32;
        u.extra[0] = cascades;
        u.sun_matrix = matrix(0);
        // Strength and blend band as the scene's shadow block has them (after its matrices).
        u.sun_shadow = Vec4::new(s[144], texel, 0.0, offset_texels * s[12]);
        // The cascade is chosen by the distance from the shadows' origin (the shader's one
        // change): `sun_view.xyz` carries the origin, `w` the blend band.
        u.sun_view = Vec4::new(s[8], s[9], s[10], s[146]);
        u.sun_splits = Vec4::new(s[4], s[5], s[6], s[7]);
        u.sun_biases = Vec4::ZERO;
        u.sun_offsets = Vec4::new(s[12], s[13], s[14], s[15]) * offset_texels;
        for c in 0..4 {
            u.sun_cascade_matrices[c] = matrix(c);
        }
        u.sun_region_min = Vec4::new(s[148], s[149], s[150], s[147]);
        u.sun_region_max = Vec4::new(s[152], s[153], s[154], 0.0);
    }
    if masked {
        u.mask = Vec4::new(1.0, surface.mask.as_ref().map_or(0.0, |m| m.shader_threshold()), 0.0, 0.0);
    }
    if let Some((intensity, rotation, last)) = reflection {
        u.reflection = Vec4::new(1.0, intensity, last, rotation);
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{e:?}"));
    }

    #[test]
    fn the_capture_and_the_surface_shaders_validate() {
        validate(&capture_source(false));
        validate(&capture_source(true));
        let surface = surface_source();
        assert!(surface.contains("cascade_pick(length(world - water.sun_view.xyz), cascades)"));
        validate(&surface);
    }

    #[test]
    fn each_eye_packs_its_own_view_and_the_scene_cascades() {
        let lighting = Lighting::default();
        let eye = |x: f32| EyeCamera::new(glam::Mat4::from_translation(-Vec3::new(x, 1.6, 0.0)), glam::Mat4::IDENTITY);
        let surface = WaterSurface::default();
        let mut shadows = vec![0.0f32; 16 + 8 * 16 + 12];
        shadows[0] = 2.0;
        shadows[1] = 2.0;
        shadows[2] = 1.5;
        shadows[3] = 1.0 / 2048.0;
        shadows[4..6].copy_from_slice(&[8.0, 30.0]);
        shadows[8..11].copy_from_slice(&[1.0, 2.0, 3.0]);
        shadows[12..14].copy_from_slice(&[0.01, 0.04]);
        // Strength 0.7, spot strength 1, blend band 0.2, a region from (-5, -1, -6) to (5, 4, 2).
        shadows[144..148].copy_from_slice(&[0.7, 1.0, 0.2, 1.0]);
        shadows[148..151].copy_from_slice(&[-5.0, -1.0, -6.0]);
        shadows[152..155].copy_from_slice(&[5.0, 4.0, 2.0]);
        let left = pack_uniforms(&eye(-0.03), &lighting, None, None, false, &surface, 1.0, &[], Some(&shadows));
        let right = pack_uniforms(&eye(0.03), &lighting, None, None, false, &surface, 1.0, &[], Some(&shadows));
        assert_ne!(left.view_projection, right.view_projection);
        assert!((left.camera.x + 0.03).abs() < 1e-6 && (right.camera.x - 0.03).abs() < 1e-6);
        assert_eq!(left.switches[2], 1, "the default look receives shadows");
        assert_eq!((left.extra[0], left.counts[2]), (2, 2));
        assert_eq!(left.sun_view, Vec4::new(1.0, 2.0, 3.0, 0.2), "the origin the cascades are measured from, and the blend band");
        assert_eq!(left.sun_shadow.x, 0.7, "the strength");
        assert_eq!((left.sun_region_min, left.sun_region_max), (Vec4::new(-5.0, -1.0, -6.0, 1.0), Vec4::new(5.0, 4.0, 2.0, 0.0)), "the region");
        assert_eq!(left.sun_splits.truncate().truncate(), Vec2::new(8.0, 30.0));
        assert!((left.sun_offsets.x - 0.015).abs() < 1e-6 && (left.sun_offsets.y - 0.06).abs() < 1e-6);
        let none = pack_uniforms(&eye(0.0), &lighting, None, None, false, &surface, 1.0, &[], None);
        assert_eq!((none.switches[2], none.extra[0]), (0, 0), "no shadows: none sampled");
    }
}
