//! The mesh renderer: meshes the application built ([`MeshData`]), lit materials
//! ([`LitMaterial`]) and mesh instances (a mesh with a material at a world transform), drawn in
//! both eyes.
//!
//! It is the retained form of the C# `MeshRenderer`: instead of `Begin`/`Draw`/`End` every frame,
//! an instance exists from its creation until it is destroyed, and the renderer merges the
//! instances of one mesh and material into one instanced draw per eye (the C#
//! `DrawInstanced(spans)` becomes many instances). Culling is against the union of both eyes'
//! frusta, once per frame; translucent instances are drawn after everything opaque, sorted far
//! to near from the point between the eyes. Instances with a mirroring transform (negative
//! determinant) are drawn with the winding flipped, so their outside stays their front.
//!
//! Lit meshes share the scene's local lights and shadows with the models: they are lit by the
//! chosen local lights, receive the sun's and the spotlights' shadows, and cast into the shadow
//! maps (opaque and alpha-tested materials; unlit ones neither cast nor receive).

use std::collections::HashMap;

use glam::{Mat4, Vec3};

use crate::bounds::Aabb;
use crate::color4::Color4;
use crate::data::SamplerInfo;
use crate::error::GraphicsError;
use crate::ids::{MaterialId, MeshId, MeshInstanceId, Slots, TextureId};
use crate::meshes::{MeshData, MeshVertex};
use crate::render::gpu::{GpuTexture, create_sampler, push_rows};
use crate::render::gpu::SHADOW_FORMAT;
use crate::render::models::{SharedShading, buffer_with};
use crate::settings::{EyeCamera, Fog, Lighting};

/// How a [`LitMaterial`] treats alpha (C#: `MaterialAlphaMode` of `LitMaterial`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LitAlphaMode {
    /// Alpha-blended when the base colour's alpha is below 1, otherwise opaque.
    #[default]
    Auto,
    /// Opaque: alpha is ignored.
    Opaque,
    /// Alpha-tested: fragments below the alpha cutoff are discarded, the rest are opaque.
    Mask,
    /// Alpha-blended (straight alpha), drawn after the opaque draws with depth writes off.
    Blend,
}

/// The surface of a mesh (C#: `LitMaterial`): a base colour, an optional base-colour texture,
/// Blinn-Phong specular settings, whether both faces are drawn, an alpha mode and a
/// texture-coordinate transform. All values with the C# defaults from [`LitMaterial::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LitMaterial {
    /// The base colour, linear RGBA (multiplied by the vertex colour and the texture).
    pub base_color: Color4,
    /// The base-colour texture (None: white).
    pub texture: Option<TextureId>,
    /// How the texture is sampled (None: linear filtering, repeating).
    pub sampler: Option<SamplerInfo>,
    /// True to draw back faces too, with flipped normals; false culls them.
    pub double_sided: bool,
    /// The specular exponent (default 32).
    pub shininess: f32,
    /// The specular strength (default 0.25; 0 for none).
    pub specular_strength: f32,
    /// True: the base colour as it is, without light or fog.
    pub unlit: bool,
    /// The alpha mode (default Auto).
    pub alpha_mode: LitAlphaMode,
    /// The cutoff of [`LitAlphaMode::Mask`] (default 0.5).
    pub alpha_cutoff: f32,
    /// The texture-coordinate transform in C#'s `Matrix3x2` order (M11, M12, M21, M22, M31,
    /// M32): uv' = (M11 u + M21 v + M31, M12 u + M22 v + M32). Default identity.
    pub texture_transform: [f32; 6],
}

impl LitMaterial {
    /// A material of a base colour with the C# defaults.
    pub fn new(base_color: Color4) -> LitMaterial {
        LitMaterial { base_color, texture: None, sampler: None, double_sided: false, shininess: 32.0, specular_strength: 0.25, unlit: false, alpha_mode: LitAlphaMode::Auto, alpha_cutoff: 0.5, texture_transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] }
    }

    /// True when the renderer alpha-blends the material.
    pub fn is_translucent(&self) -> bool {
        self.alpha_mode == LitAlphaMode::Blend || (self.alpha_mode == LitAlphaMode::Auto && self.base_color.a < 0.999)
    }

    /// The uniform block (layout: `Material` in mesh.wgsl).
    fn uniforms(&self) -> [f32; 16] {
        let alpha = match self.alpha_mode {
            LitAlphaMode::Opaque => -1.0,
            LitAlphaMode::Mask => self.alpha_cutoff.max(1e-6),
            _ => 0.0,
        };
        let t = self.texture_transform;
        [
            self.base_color.r,
            self.base_color.g,
            self.base_color.b,
            self.base_color.a,
            self.shininess.max(1.0),
            self.specular_strength,
            if self.unlit { 1.0 } else { 0.0 },
            alpha,
            t[0],
            t[2],
            t[4],
            0.0,
            t[1],
            t[3],
            t[5],
            0.0,
        ]
    }
}

pub(crate) struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    pub(crate) bounds: Aabb,
    pub(crate) vertex_count: u32,
}

pub(crate) struct GpuLitMaterial {
    pub(crate) desc: LitMaterial,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

pub(crate) struct MeshInstance {
    pub(crate) mesh: MeshId,
    pub(crate) material: MaterialId,
    pub(crate) world: Mat4,
    pub(crate) visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct PipelineKey {
    double_sided: bool,
    translucent: bool,
    mirrored: bool,
    /// Local lights are shaded (LOCAL_LIGHTS).
    local_lights: bool,
    /// Shadow maps are sampled (SHADOWS).
    shadows: bool,
    /// The depth-only shadow pipeline (casting).
    caster: bool,
    /// Drawn into the HDR path's half-float target.
    hdr: bool,
    /// The one-pass variant drawing both eyes (render/multiview.rs).
    multiview: bool,
}

#[derive(Clone, Copy, Debug)]
struct MeshDraw {
    pipeline: usize,
    material: MaterialId,
    mesh: MeshId,
    first_instance: u32,
    instance_count: u32,
}

/// Bytes of one instance record: the world matrix's top three rows.
const INSTANCE_BYTES: u64 = 48;
/// Bytes of the frame uniform block (layout: `Frame` in mesh.wgsl).
const FRAME_FLOATS: usize = 16 + 7 * 4;

pub(crate) struct MeshRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    color_format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
    anisotropy: u16,
    pub(crate) meshes: Slots<MeshId, GpuMesh>,
    pub(crate) materials: Slots<MaterialId, GpuLitMaterial>,
    pub(crate) instances: Slots<MeshInstanceId, MeshInstance>,
    frame_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    /// The shader per (FADED, LOCAL_LIGHTS, SHADOWS), made on first use (a scene without meshes
    /// never compiles it).
    modules: HashMap<(bool, bool, bool, bool), wgpu::ShaderModule>,
    pipelines: Vec<wgpu::RenderPipeline>,
    by_key: HashMap<PipelineKey, usize>,
    /// The key of each pipeline, and its one-pass (multiview) twin once made.
    keys: Vec<PipelineKey>,
    twins: Vec<Option<usize>>,
    /// Multiview: prepare the one-pass twins and the frame pair (set by the scene).
    pub(crate) multiview: bool,
    /// Multiview: both eyes' frame blocks in one buffer, and its group (with the shared shading
    /// epoch it was made with).
    frame_pair: Option<wgpu::Buffer>,
    pair_group: Option<(u64, wgpu::BindGroup)>,
    frame_buffers: [wgpu::Buffer; 2],
    /// The eyes' frame groups, made with the shared shading resources of the epoch they name.
    frame_groups: Option<(u64, [wgpu::BindGroup; 2])>,
    /// The shadow views' frame blocks and groups (eight, made with the first shadow view).
    shadow_frames: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    /// This frame's shadow casters per shadow layer.
    shadow_draws: Vec<(u32, Vec<MeshDraw>)>,
    instance_buffer: wgpu::Buffer,
    white: wgpu::TextureView,
    draws: Vec<MeshDraw>,
    blended: Vec<MeshDraw>,
    records: Vec<f32>,
    pub(crate) drawn: u32,
    pub(crate) triangles: u64,
}

impl MeshRenderer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, sample_count: u32, anisotropy: u16, white: &GpuTexture) -> MeshRenderer {
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
        // The frame: its block, then the local lights and the shadows the models share (bindings
        // 3 to 6, as in the model shader).
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics meshes frame"),
            entries: &[
                uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                uniform(3, wgpu::ShaderStages::FRAGMENT),
                uniform(4, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 6, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
            ],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics meshes material"),
            entries: &[
                uniform(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics meshes"), bind_group_layouts: &[Some(&frame_layout), Some(&material_layout)], immediate_size: 0 });
        let frame_buffers = [0, 1].map(|_| device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics meshes frame"), size: (FRAME_FLOATS * 4) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics meshes instances"), size: INSTANCE_BYTES * 256, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        MeshRenderer {
            device: device.clone(),
            queue: queue.clone(),
            color_format,
            depth_format,
            sample_count,
            anisotropy,
            meshes: Slots::default(),
            materials: Slots::default(),
            instances: Slots::default(),
            frame_layout,
            material_layout,
            pipeline_layout,
            modules: HashMap::new(),
            pipelines: Vec::new(),
            by_key: HashMap::new(),
            keys: Vec::new(),
            twins: Vec::new(),
            multiview: false,
            frame_pair: None,
            pair_group: None,
            frame_buffers,
            frame_groups: None,
            shadow_frames: Vec::new(),
            shadow_draws: Vec::new(),
            instance_buffer,
            white: white.view.clone(),
            draws: Vec::new(),
            blended: Vec::new(),
            records: Vec::new(),
            drawn: 0,
            triangles: 0,
        }
    }

    pub(crate) fn create_mesh(&mut self, data: &MeshData) -> Result<MeshId, GraphicsError> {
        if data.vertices.is_empty() || data.indices.is_empty() || data.indices.len() % 3 != 0 {
            return Err(GraphicsError::new(format!("A mesh needs vertices and whole triangles: {} vertices and {} indices were given.", data.vertices.len(), data.indices.len())));
        }
        if let Some(bad) = data.indices.iter().find(|i| **i as usize >= data.vertices.len()) {
            return Err(GraphicsError::new(format!("The mesh's index {bad} names a vertex it does not have ({} vertices).", data.vertices.len())));
        }
        let (min, max) = data.get_bounds();
        let vertices = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics mesh", bytemuck::cast_slice::<MeshVertex, u8>(&data.vertices), wgpu::BufferUsages::VERTEX);
        let indices = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics mesh", bytemuck::cast_slice(&data.indices), wgpu::BufferUsages::INDEX);
        Ok(self.meshes.insert(GpuMesh { vertices, indices, index_count: data.indices.len() as u32, bounds: Aabb::new(min, max), vertex_count: data.vertices.len() as u32 }))
    }

    /// Makes or updates a material's GPU state; `texture` is the resolved base-colour texture.
    fn material_state(&self, desc: &LitMaterial, texture: Option<&GpuTexture>) -> (wgpu::Buffer, wgpu::BindGroup) {
        let uniform = buffer_with(&self.device, &self.queue, "codebrix-hmd-graphics meshes material", bytemuck::cast_slice(&desc.uniforms()), wgpu::BufferUsages::UNIFORM);
        let sampler = create_sampler(&self.device, &desc.sampler.unwrap_or_default(), self.anisotropy);
        let view = texture.map_or(&self.white, |t| &t.view);
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics meshes material"),
            layout: &self.material_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) }],
        });
        (uniform, bind_group)
    }

    pub(crate) fn create_material(&mut self, desc: &LitMaterial, texture: Option<&GpuTexture>) -> MaterialId {
        let (uniform, bind_group) = self.material_state(desc, texture);
        self.materials.insert(GpuLitMaterial { desc: *desc, uniform, bind_group })
    }

    /// Changes a material: only its uniform block is written when the texture and sampler stay
    /// the same; otherwise its bind group is made again.
    pub(crate) fn set_material(&mut self, id: MaterialId, desc: &LitMaterial, texture: Option<&GpuTexture>) -> bool {
        let Some(existing) = self.materials.get(id) else {
            return false;
        };
        if existing.desc.texture == desc.texture && existing.desc.sampler == desc.sampler {
            self.queue.write_buffer(&existing.uniform, 0, bytemuck::cast_slice(&desc.uniforms()));
            self.materials.get_mut(id).expect("checked").desc = *desc;
        } else {
            let (uniform, bind_group) = self.material_state(desc, texture);
            *self.materials.get_mut(id).expect("checked") = GpuLitMaterial { desc: *desc, uniform, bind_group };
        }
        true
    }

    /// Makes the one-pass (multiview) pipelines of plain lit meshes (opaque and translucent,
    /// one- and two-sided; no local lights, shadows or HDR) ahead of the first one-pass frame, so
    /// that a switch to one pass in the middle of a walk makes none on the render thread.
    pub(crate) fn premake_multiview(&mut self) {
        for double_sided in [false, true] {
            for translucent in [false, true] {
                self.pipeline(PipelineKey { double_sided, translucent, mirrored: false, local_lights: false, shadows: false, caster: false, hdr: false, multiview: true });
            }
        }
    }

    fn pipeline(&mut self, key: PipelineKey) -> usize {
        if let Some(index) = self.by_key.get(&key) {
            return *index;
        }
        let module = self.modules.entry((key.translucent, key.local_lights, key.shadows, key.multiview)).or_insert_with(|| {
            let source = mesh_shader_source(key.translucent, key.local_lights, key.shadows);
            let source = if key.multiview { crate::render::multiview::multiview_source(&source, "frame", crate::render::multiview::FRAME_PER_EYE) } else { source };
            self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics meshes"), source: wgpu::ShaderSource::Wgsl(source.into()) })
        });
        let vertex = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4];
        let instance = wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4];
        let blend = key.translucent.then_some(wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        });
        let pipeline = if key.caster {
            // Depth only into a shadow map: every face, alpha-tested materials tested, the
            // models' slope-scaled bias.
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("codebrix-hmd-graphics meshes shadow"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[
                        wgpu::VertexBufferLayout { array_stride: 48, step_mode: wgpu::VertexStepMode::Vertex, attributes: &vertex },
                        wgpu::VertexBufferLayout { array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance },
                    ],
                },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
                primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: SHADOW_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        } else {
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics meshes"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    wgpu::VertexBufferLayout { array_stride: 48, step_mode: wgpu::VertexStepMode::Vertex, attributes: &vertex },
                    wgpu::VertexBufferLayout { array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance },
                ],
            },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: if key.hdr { crate::render::gpu::HDR_FORMAT } else { self.color_format }, blend, write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState { cull_mode: if key.double_sided { None } else { Some(wgpu::Face::Back) }, front_face: if key.mirrored { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw }, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: self.depth_format, depth_write_enabled: Some(!key.translucent), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: self.sample_count, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: if key.multiview { crate::render::multiview::both_views() } else { None },
            cache: None,
        })
        };
        self.pipelines.push(pipeline);
        self.keys.push(key);
        self.twins.push(None);
        self.by_key.insert(key, self.pipelines.len() - 1);
        self.pipelines.len() - 1
    }

    /// Makes the frame groups again when the shared shading resources changed.
    fn bind_shared(&mut self, shared: &SharedShading<'_>) {
        if self.frame_groups.as_ref().is_some_and(|g| g.0 == shared.epoch) {
            return;
        }
        let group = |frame: &wgpu::Buffer, maps: &wgpu::TextureView| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("codebrix-hmd-graphics meshes frame"),
                layout: &self.frame_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: shared.lights.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: shared.shadow_block.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(maps) },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(shared.shadow_sampler) },
                ],
            })
        };
        let groups = [0, 1].map(|i| group(&self.frame_buffers[i], shared.shadow_maps));
        // The shadow views' groups bind the 1 x 1 stand-in (a pass cannot sample the map it writes).
        let shadow_frames: Vec<(wgpu::Buffer, wgpu::BindGroup)> = (0..8)
            .map(|_| {
                let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics meshes shadow view"), size: (FRAME_FLOATS * 4) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                let g = group(&b, shared.dummy_maps);
                (b, g)
            })
            .collect();
        self.frame_groups = Some((shared.epoch, groups));
        self.shadow_frames = shadow_frames;
    }

    /// Culls, sorts and uploads the instances, and writes both eyes' frame uniforms; also the
    /// casters of each shadow view in `shared`.
    pub(crate) fn prepare(&mut self, eyes: &[EyeCamera; 2], lighting: &Lighting, fog: &Fog, culling: bool, shared: &SharedShading<'_>) {
        self.draws.clear();
        self.blended.clear();
        self.records.clear();
        self.shadow_draws.clear();
        self.drawn = 0;
        self.triangles = 0;
        if self.instances.len() == 0 {
            return;
        }
        self.bind_shared(shared);
        let local_lights = shared.light_count > 0;
        let shadows = !shared.views.is_empty();
        let frusta = [eyes[0].frustum(), eyes[1].frustum()];
        let center = (eyes[0].position + eyes[1].position) * 0.5;
        // (key, material, mesh, world, distance) of every instance drawn.
        let mut visible: Vec<(PipelineKey, MaterialId, MeshId, Mat4, f32)> = Vec::new();
        for (_, instance) in self.instances.iter() {
            if !instance.visible {
                continue;
            }
            let (Some(mesh), Some(material)) = (self.meshes.get(instance.mesh), self.materials.get(instance.material)) else {
                continue;
            };
            let world_bounds = mesh.bounds.transformed(&instance.world);
            if culling && !frusta[0].intersects_box(&world_bounds) && !frusta[1].intersects_box(&world_bounds) {
                continue;
            }
            let mirrored = instance.world.determinant() < 0.0;
            let lit = !material.desc.unlit;
            let key = PipelineKey { double_sided: material.desc.double_sided, translucent: material.desc.is_translucent(), mirrored, local_lights: local_lights && lit, shadows: shadows && lit, caster: false, hdr: shared.hdr, multiview: false };
            visible.push((key, instance.material, instance.mesh, instance.world, world_bounds.center().distance(center)));
        }
        // Opaque: grouped by pipeline, material and mesh (one instanced draw per group);
        // translucent: far to near, one draw each.
        visible.sort_by(|a, b| a.0.translucent.cmp(&b.0.translucent).then_with(|| if a.0.translucent { b.4.total_cmp(&a.4) } else { (a.0.double_sided, a.0.mirrored, a.1, a.2).cmp(&(b.0.double_sided, b.0.mirrored, b.1, b.2)) }));
        for (key, material, mesh, world, _) in visible {
            let pipeline = self.pipeline(key);
            let first = (self.records.len() / 12) as u32;
            push_rows(&mut self.records, &world);
            self.drawn += 1;
            self.triangles += u64::from(self.meshes.get(mesh).map_or(0, |m| m.index_count / 3));
            let list = if key.translucent { &mut self.blended } else { &mut self.draws };
            match list.last_mut() {
                Some(last) if !key.translucent && last.pipeline == pipeline && last.material == material && last.mesh == mesh => last.instance_count += 1,
                _ => list.push(MeshDraw { pipeline, material, mesh, first_instance: first, instance_count: 1 }),
            }
        }
        // The casters of each shadow view: opaque and alpha-tested lit instances whose bounds
        // reach into the view's volume.
        for (layer, matrix) in shared.views {
            let volume = crate::render::shadows::view_volume(matrix);
            let mut casters: Vec<(MaterialId, MeshId, Mat4)> = Vec::new();
            for (_, instance) in self.instances.iter() {
                let (Some(mesh), Some(material)) = (self.meshes.get(instance.mesh), self.materials.get(instance.material)) else {
                    continue;
                };
                if !instance.visible || material.desc.unlit || material.desc.is_translucent() || !volume.intersects_box(&mesh.bounds.transformed(&instance.world)) {
                    continue;
                }
                casters.push((instance.material, instance.mesh, instance.world));
            }
            casters.sort_by_key(|c| (c.0, c.1));
            let pipeline = self.pipeline(PipelineKey { double_sided: true, translucent: false, mirrored: false, local_lights: false, shadows: false, caster: true, hdr: false, multiview: false });
            let mut draws: Vec<MeshDraw> = Vec::new();
            for (material, mesh, world) in casters {
                let first = (self.records.len() / 12) as u32;
                push_rows(&mut self.records, &world);
                match draws.last_mut() {
                    Some(last) if last.material == material && last.mesh == mesh => last.instance_count += 1,
                    _ => draws.push(MeshDraw { pipeline, material, mesh, first_instance: first, instance_count: 1 }),
                }
            }
            if let Some((b, _)) = self.shadow_frames.get(*layer as usize) {
                let mut u = [0.0f32; FRAME_FLOATS];
                u[0..16].copy_from_slice(&matrix.to_cols_array());
                self.queue.write_buffer(b, 0, bytemuck::cast_slice(&u));
            }
            self.shadow_draws.push((*layer, draws));
        }
        let bytes = (self.records.len() * 4) as u64;
        if bytes > self.instance_buffer.size() {
            self.instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics meshes instances"), size: bytes.next_power_of_two(), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        }
        self.queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&self.records));
        for (eye, camera) in eyes.iter().enumerate() {
            let mut u = [0.0f32; FRAME_FLOATS];
            u[0..16].copy_from_slice(&camera.view_projection().to_cols_array());
            u[16..20].copy_from_slice(&camera.position.extend(1.0).to_array());
            u[20..24].copy_from_slice(&lighting.sun_direction.normalize_or(-Vec3::Y).extend(0.0).to_array());
            u[24..28].copy_from_slice(&lighting.sun_color.extend(0.0).to_array());
            let up = lighting.up_folded();
            u[28..32].copy_from_slice(&lighting.sky_ambient.extend(up[0]).to_array());
            u[32..36].copy_from_slice(&lighting.ground_ambient.extend(up[1]).to_array());
            u[36..40].copy_from_slice(&fog.color.extend(fog.max_amount.clamp(0.0, 1.0)).to_array());
            u[40..44].copy_from_slice(&[fog.start, 1.0 / (fog.end - fog.start).max(0.001), 0.0, 0.0]);
            self.queue.write_buffer(&self.frame_buffers[eye], 0, bytemuck::cast_slice(&u));
            if self.multiview {
                let pair = self.frame_pair.get_or_insert_with(|| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics meshes frame pair"), size: (2 * FRAME_FLOATS * 4) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
                self.queue.write_buffer(pair, (eye * FRAME_FLOATS * 4) as u64, bytemuck::cast_slice(&u));
            }
        }
        if self.multiview {
            // The one-pass twins of this frame's pipelines, and the pair's group.
            let used: Vec<usize> = self.draws.iter().chain(&self.blended).map(|d| d.pipeline).collect();
            for index in used {
                if self.twins[index].is_none() {
                    let twin = self.pipeline(PipelineKey { multiview: true, ..self.keys[index] });
                    self.twins[index] = Some(twin);
                }
            }
            if self.pair_group.as_ref().is_none_or(|g| g.0 != shared.epoch)
                && let Some(pair) = &self.frame_pair
            {
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("codebrix-hmd-graphics meshes frame pair"),
                    layout: &self.frame_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: pair.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 3, resource: shared.lights.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 4, resource: shared.shadow_block.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(shared.shadow_maps) },
                        wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(shared.shadow_sampler) },
                    ],
                });
                self.pair_group = Some((shared.epoch, group));
            }
        }
    }

    /// Records `draws` for eye `eye`, or for both eyes in one pass
    /// ([`crate::render::models::BOTH_EYES`]: the one-pass twins with the frame pair).
    fn record(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize, draws: &[MeshDraw]) {
        let Some((_, groups)) = &self.frame_groups else {
            return;
        };
        if draws.is_empty() {
            return;
        }
        if eye == crate::render::models::BOTH_EYES {
            let Some((_, group)) = &self.pair_group else {
                return;
            };
            pass.set_bind_group(0, group, &[]);
            let twins: Vec<MeshDraw> = draws.iter().filter_map(|d| self.twins[d.pipeline].map(|pipeline| MeshDraw { pipeline, ..*d })).collect();
            self.record_with(pass, &twins);
            return;
        }
        pass.set_bind_group(0, &groups[eye.min(1)], &[]);
        self.record_with(pass, draws);
    }

    /// Draws this frame's casters of shadow layer `layer` into its shadow pass.
    pub(crate) fn draw_shadow(&self, pass: &mut wgpu::RenderPass<'_>, layer: u32) {
        let Some((_, draws)) = self.shadow_draws.iter().find(|d| d.0 == layer) else {
            return;
        };
        let Some((_, group)) = self.shadow_frames.get(layer as usize) else {
            return;
        };
        if draws.is_empty() {
            return;
        }
        pass.set_bind_group(0, group, &[]);
        self.record_with(pass, draws);
    }

    fn record_with(&self, pass: &mut wgpu::RenderPass<'_>, draws: &[MeshDraw]) {
        pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
        let mut bound: (Option<usize>, Option<MaterialId>, Option<MeshId>) = (None, None, None);
        for d in draws {
            let (Some(mesh), Some(material)) = (self.meshes.get(d.mesh), self.materials.get(d.material)) else {
                continue;
            };
            if bound.0 != Some(d.pipeline) {
                pass.set_pipeline(&self.pipelines[d.pipeline]);
                bound.0 = Some(d.pipeline);
            }
            if bound.1 != Some(d.material) {
                pass.set_bind_group(1, &material.bind_group, &[]);
                bound.1 = Some(d.material);
            }
            if bound.2 != Some(d.mesh) {
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                bound.2 = Some(d.mesh);
            }
            pass.draw_indexed(0..mesh.index_count, 0, d.first_instance..d.first_instance + d.instance_count);
        }
    }

    pub(crate) fn draw_opaque(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        self.record(pass, eye, &self.draws);
    }

    pub(crate) fn draw_blended(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        self.record(pass, eye, &self.blended);
    }

    pub(crate) fn draw_calls(&self) -> u32 {
        (self.draws.len() + self.blended.len()) as u32
    }
}

/// The lit-mesh shader of one variant: its constants, mesh.wgsl and the shared shading.
pub(crate) fn mesh_shader_source(faded: bool, local_lights: bool, shadows: bool) -> String {
    format!("const FADED: bool = {faded};\nconst LOCAL_LIGHTS: bool = {local_lights};\nconst SHADOWS: bool = {shadows};\n{}\n{}", include_str!("mesh.wgsl"), include_str!("../render/shading.wgsl"))
}
