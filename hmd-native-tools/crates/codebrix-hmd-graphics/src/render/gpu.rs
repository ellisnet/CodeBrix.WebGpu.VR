//! GPU resources of models: textures with their mip chains, samplers, materials (uniforms and
//! bind groups) and geometry buffers; the pipelines and their cache.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Mat4;

use crate::data::{MaterialAlphaMode, ModelData, SamplerInfo, TextureData};

/// The model shader's source.
/// The environment skybox (its own Frame view of the frame block, then the tone operators).
pub(crate) const SKYBOX_SHADER: &str = concat!(include_str!("skybox.wgsl"), "\n", include_str!("tone.wgsl"));
pub(crate) const MODEL_SHADER: &str = concat!(include_str!("model.wgsl"), "\n", include_str!("shading.wgsl"), "\n", include_str!("tone.wgsl"), "\n", include_str!("environment.wgsl"));
/// The ground shader's source.
/// The ground's variants: bits 0-2 the shading paths, then 8 x the tone constant (0 to 6).
pub(crate) const GROUND_VARIANTS: usize = 56;

/// The ground shader of a variant: GROUND_LIGHTS (local lights), GROUND_SHADOWS (shadow maps),
/// GROUND_IMAGE (image-based ambient); each off costs nothing.
pub(crate) fn ground_source(bits: usize) -> String {
    format!("const GROUND_LIGHTS: bool = {};\nconst GROUND_SHADOWS: bool = {};\nconst GROUND_IMAGE: bool = {};\nconst TONE: u32 = {}u;\n{GROUND_SHADER}", bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits / 8)
}

pub(crate) const GROUND_SHADER: &str = concat!(include_str!("ground.wgsl"), "\n", include_str!("shading.wgsl"), "\n", include_str!("tone.wgsl"), "\n", include_str!("environment.wgsl"));

/// The hidden-area mask shader: clip-space triangles at depth 0 (the near plane).
pub(crate) const MASK_SHADER: &str = "@vertex fn vs_mask(@location(0) p: vec2<f32>) -> @builtin(position) vec4<f32> { return vec4<f32>(p, 0.0, 1.0); }\n@fragment fn fs_mask() -> @location(0) vec4<f32> { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }\n";

/// Bytes of one instance record: three matrix rows (f32 x 4 each), the highlight (f16 x 4),
/// the tint (unorm8 x 4) and the joint base (u32).
pub(crate) const INSTANCE_BYTES: u64 = 64;
/// Bytes of one GPU vertex: position f32 x 3, normal and tangent snorm8 x 4, texture
/// coordinates f32 x 2, colour unorm8 x 4 (the model data's 64-byte vertex packed: vertex fetch
/// bandwidth is what limits the development GPU, an Intel UHD 770).
pub(crate) const VERTEX_BYTES: u64 = 32;
/// Bytes of one GPU skin vertex: joints uint8 x 4, weights unorm16 x 4.
pub(crate) const SKIN_BYTES: u64 = 12;
/// Bytes of one GPU skin vertex of a skin with more than 256 joints: joints uint16 x 4,
/// weights unorm16 x 4.
pub(crate) const WIDE_SKIN_BYTES: u64 = 16;
/// The pipeline layouts of the fixed pipelines (the sky, the ground, the mask, the skybox).
#[derive(Clone)]
pub(crate) struct FixedLayouts {
    sky: wgpu::PipelineLayout,
    ground: wgpu::PipelineLayout,
    mask: wgpu::PipelineLayout,
    skybox: wgpu::PipelineLayout,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
}

/// The fixed pipelines for one colour format: the gradient sky, the ground, the hidden-area mask
/// and the environment skybox.
pub(crate) struct FixedPipelines {
    pub(crate) sky: wgpu::RenderPipeline,
    /// The ground's variants (index: 1 local lights, 2 shadows, 4 image light; 0 made at once,
    /// the others on first use).
    pub(crate) grounds: Vec<Option<wgpu::RenderPipeline>>,
    pub(crate) mask: wgpu::RenderPipeline,
    pub(crate) skybox: wgpu::RenderPipeline,
}

/// With `multiview`, the variants that draw both eyes in one pass (render/multiview.rs).
fn fixed_pipelines(device: &wgpu::Device, layouts: &FixedLayouts, format: wgpu::TextureFormat, multiview: bool) -> FixedPipelines {
    let views = if multiview { super::multiview::both_views() } else { None };
    let mv = |source: String| if multiview { super::multiview::multiview_source(&source, "frame", super::multiview::FRAME_PER_EYE) } else { source };
    let (sky_layout, mask_layout) = (&layouts.sky, &layouts.mask);
    let (depth_format, sample_count) = (layouts.depth_format, layouts.sample_count);
        let sky_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics models sky"), source: wgpu::ShaderSource::Wgsl(mv(shader_source(&Variant::default())).into()) });
        let multisample = wgpu::MultisampleState { count: sample_count, mask: !0, alpha_to_coverage_enabled: false };
        let sky = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics models sky"),
            layout: Some(sky_layout),
            vertex: wgpu::VertexState { module: &sky_module, entry_point: Some("vs_sky"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &sky_module, entry_point: Some("fs_sky"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample,
            multiview_mask: views,
            cache: None,
        });
        let ground = ground_pipeline(device, layouts, format, 0, multiview);
        // The multiview mask holds both eyes' triangles, each vertex with its eye in z.
        let mask_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics models mask"), source: wgpu::ShaderSource::Wgsl(if multiview { super::multiview::MASK_SHADER_MULTIVIEW } else { MASK_SHADER }.into()) });
        let mask = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics models mask"),
            layout: Some(mask_layout),
            vertex: wgpu::VertexState {
                module: &mask_module,
                entry_point: Some("vs_mask"),
                compilation_options: Default::default(),
                buffers: &[if multiview { wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] } } else { wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2] } }],
            },
            fragment: Some(wgpu::FragmentState { module: &mask_module, entry_point: Some("fs_mask"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: format, blend: None, write_mask: wgpu::ColorWrites::empty() })] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: depth_format, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
            multisample,
            multiview_mask: views,
            cache: None,
        });
    let skybox_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics skybox"), source: wgpu::ShaderSource::Wgsl(mv(SKYBOX_SHADER.to_string()).into()) });
    let skybox = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("codebrix-hmd-graphics skybox"),
        layout: Some(&layouts.skybox),
        vertex: wgpu::VertexState { module: &skybox_module, entry_point: Some("vs_skybox"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState { module: &skybox_module, entry_point: Some("fs_skybox"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState { format: depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
        multisample,
        multiview_mask: views,
        cache: None,
    });
    let mut grounds: Vec<Option<wgpu::RenderPipeline>> = (0..GROUND_VARIANTS).map(|_| None).collect();
    grounds[0] = Some(ground);
    FixedPipelines { sky, grounds, mask, skybox }
}

/// The ground pipeline of variant `bits` (see [`ground_source`]) for a colour format.
fn ground_pipeline(device: &wgpu::Device, layouts: &FixedLayouts, format: wgpu::TextureFormat, bits: usize, multiview: bool) -> wgpu::RenderPipeline {
    let (ground_pipeline_layout, depth_format) = (&layouts.ground, layouts.depth_format);
    let multisample = wgpu::MultisampleState { count: layouts.sample_count, mask: !0, alpha_to_coverage_enabled: false };
        let source = if multiview { super::multiview::multiview_source(&ground_source(bits), "frame", super::multiview::FRAME_PER_EYE) } else { ground_source(bits) };
        let ground_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics models ground"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics models ground"),
            layout: Some(ground_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &ground_module,
                entry_point: Some("vs_ground"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] }],
            },
            fragment: Some(wgpu::FragmentState { module: &ground_module, entry_point: Some("fs_ground"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            primitive: wgpu::PrimitiveState { cull_mode: Some(wgpu::Face::Back), ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: depth_format, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Less), stencil: Default::default(), bias: Default::default() }),
            multisample,
            multiview_mask: if multiview { super::multiview::both_views() } else { None },
            cache: None,
        })
}

/// The format of the HDR path's scene target.
pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The format of the shadow maps.
pub(crate) const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Bytes of the frame uniform block.
pub(crate) const FRAME_BYTES: u64 = 2 * 64 + 10 * 16;

/// A texture on the GPU.
pub(crate) struct GpuTexture {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) bytes: u64,
}

/// Uploads a texture's whole mip chain.
pub(crate) fn upload_texture(device: &wgpu::Device, queue: &wgpu::Queue, data: &TextureData) -> GpuTexture {
    let levels = data.mip_levels();
    upload_levels(device, queue, &data.name, levels, data.srgb)
}

/// Uploads mip levels as one texture.
pub(crate) fn upload_levels(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, levels: &[crate::data::MipLevel], srgb: bool) -> GpuTexture {
    let format = if srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: levels[0].width, height: levels[0].height, depth_or_array_layers: 1 },
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut bytes = 0;
    for (level, mip) in levels.iter().enumerate() {
        // In bands of at most UPLOAD_CHUNK bytes: each write holds the queue's lock while it
        // copies its data, and a texture written whole from a loading thread (16 MB for 2k) made
        // the render thread wait tens of milliseconds for its own small writes (a missed refresh).
        let row = mip.width as usize * 4;
        let rows_per_band = (UPLOAD_CHUNK / row.max(1)).max(1) as u32;
        let mut y = 0;
        while y < mip.height {
            let rows = rows_per_band.min(mip.height - y);
            let start = y as usize * row;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: level as u32, origin: wgpu::Origin3d { x: 0, y, z: 0 }, aspect: wgpu::TextureAspect::All },
                &mip.pixels[start..start + rows as usize * row],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(mip.width * 4), rows_per_image: Some(rows) },
                wgpu::Extent3d { width: mip.width, height: rows, depth_or_array_layers: 1 },
            );
            y += rows;
        }
        bytes += mip.pixels.len() as u64;
    }
    GpuTexture { view: texture.create_view(&wgpu::TextureViewDescriptor::default()), texture, bytes }
}

/// The most bytes one upload call writes (textures in row bands, buffers in pieces): see
/// [`upload_levels`].
pub(crate) const UPLOAD_CHUNK: usize = 1 << 20;

/// A 1 x 1 texture of one colour.
pub(crate) fn solid_texture(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, rgba: [u8; 4], srgb: bool) -> GpuTexture {
    upload_levels(device, queue, label, &[crate::data::MipLevel { width: 1, height: 1, pixels: rgba.to_vec() }], srgb)
}

/// The shader variant and fixed-function state of a draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PipelineKey {
    pub(crate) skinned: bool,
    pub(crate) alpha: MaterialAlphaMode,
    pub(crate) double_sided: bool,
    pub(crate) foliage: bool,
    pub(crate) normal_map: bool,
    pub(crate) unlit: bool,
    /// Which faces a blended double-sided part draws in this draw: 0 both (culling by the
    /// material), 1 back faces only, 2 front faces only.
    pub(crate) faces: u8,
    /// An opaque part of an instance drawn with an opacity below 1.
    pub(crate) faded: bool,
    /// The depth pre-pass ([`crate::QualitySettings::depth_prepass`]): 0 none (one pass),
    /// 1 the depth-only draw, 2 the shading draw after it (depth compared, not written; no
    /// alpha test: the pre-pass did it).
    pub(crate) stage: u8,
    /// The instance's transform mirrors (negative determinant): the winding that faces out is
    /// clockwise, so the front face is flipped.
    pub(crate) mirrored: bool,
    /// Every texture slot has its own transform and texture-coordinate set.
    pub(crate) slot_uv: bool,
    /// The model's TEXCOORD_1 stream is bound (a slot of the material samples it).
    pub(crate) uv1: bool,
    /// Morph targets are applied (a mesh of the model has them).
    pub(crate) morphed: bool,
    /// The skin stream stores 16-bit joint numbers (a skin of the model has more than 256
    /// joints) instead of 8-bit ones.
    pub(crate) wide_joints: bool,
    /// Local lights are shaded (the frame has at least one).
    pub(crate) local_lights: bool,
    /// Shadow maps are sampled (the frame has sun or spot shadows).
    pub(crate) shadows: bool,
    /// The ambient light comes from an environment (image-based light).
    pub(crate) image_light: bool,
    /// The pipeline draws into the half-float target of the HDR path instead of the eye format.
    pub(crate) hdr: bool,
    /// The tone operator fixed in the shader (number + 1; 0 read from the frame at run time). A
    /// constant per pipeline: a run-time choice per pixel cost about 0.2 ms in the forest.
    pub(crate) tone: u8,
    /// The one-pass variant drawing both eyes (render/multiview.rs).
    pub(crate) multiview: bool,
    /// A level of a level-of-detail instance in its fade band: drawn with the dither of its
    /// record's code (a variant of its own, so that draws without a fade keep shaders without a
    /// discard and their early depth test).
    pub(crate) dither: bool,
}

impl PipelineKey {
    /// The vertex-buffer slots of this kind of draw: (skin, TEXCOORD_1, morph), each None when
    /// not bound. Slot 0 is the vertices, slot 1 the instance records; the others follow in this
    /// order without gaps.
    pub(crate) fn slots(&self) -> (Option<u32>, Option<u32>, Option<u32>) {
        let mut next = 2;
        let mut take = |on: bool| {
            on.then(|| {
                next += 1;
                next - 1
            })
        };
        let skin = take(self.skinned);
        let uv1 = take(self.uv1);
        let morph = take(self.morphed);
        (skin, uv1, morph)
    }
}

/// The renderer's pipelines and the layouts they share.
pub(crate) struct Pipelines {
    pub(crate) frame_layout: wgpu::BindGroupLayout,
    pub(crate) material_layout: wgpu::BindGroupLayout,
    pub(crate) ground_layout: wgpu::BindGroupLayout,
    /// The layout of the skybox's group 1 (its cubes, sampler and parameters).
    pub(crate) skybox_group_layout: wgpu::BindGroupLayout,
    pub(crate) factory: PipelineFactory,
    /// The sky, ground, hidden-area mask (triangles in clip space written at depth 0, no colour)
    /// and skybox pipelines for the eye format, and for the HDR target once it was used.
    pub(crate) fixed: FixedPipelines,
    pub(crate) hdr_fixed: Option<FixedPipelines>,
    /// The same for the one-pass (multiview) eye pass: eye format, HDR target (on first use).
    pub(crate) mv_fixed: Option<FixedPipelines>,
    pub(crate) mv_hdr_fixed: Option<FixedPipelines>,
    fixed_layouts: FixedLayouts,
    pub(crate) list: Vec<wgpu::RenderPipeline>,
    /// The key of each pipeline of `list` (which vertex buffers its draws bind).
    pub(crate) keys: Vec<PipelineKey>,
    by_key: HashMap<PipelineKey, usize>,
    /// The layout of a model's morph deltas (group 2 of morphed pipelines).
    pub(crate) morph_layout: wgpu::BindGroupLayout,
    /// The keys of the pipelines made on the calling (render) thread since the last
    /// [`Scene::take_pipelines_made`](crate::Scene::take_pipelines_made) (diagnostics).
    pub(crate) made: Vec<PipelineKey>,
}

/// What making a model pipeline needs (cloneable, so that a loading thread can make them).
#[derive(Clone)]
pub(crate) struct PipelineFactory {
    model_layout: wgpu::PipelineLayout,
    morph_pipeline_layout: wgpu::PipelineLayout,
    color_format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn cube_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::Cube, multisampled: false },
        count: None,
    }
}

fn storage_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None }
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, sample_count: u32) -> Pipelines {
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics models frame"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                storage_entry(1),
                // The morph weights of every record (read only by morphed pipelines; always
                // bound, a small buffer).
                storage_entry(2),
                // The frame's local lights (models and the ground).
                uniform_entry(3, wgpu::ShaderStages::FRAGMENT),
                // The shadow block, the shadow maps and their comparison sampler (a 1 x 1 map
                // while there are no shadows; only SHADOWS variants and the ground read them).
                uniform_entry(4, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry { binding: 5, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 6, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison), count: None },
                // Image-based light: irradiance and prefiltered cubes, the BRDF table and their
                // sampler (1 x 1 stand-ins while no environment lights the scene).
                cube_entry(7),
                cube_entry(8),
                texture_entry(9),
                sampler_entry(10),
            ],
        });
        let morph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("codebrix-hmd-graphics models morph"), entries: &[storage_entry(0)] });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics models material"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT), texture_entry(1), texture_entry(2), texture_entry(3), texture_entry(4), texture_entry(5), sampler_entry(6)],
        });
        let ground_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics models ground"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT), texture_entry(1), texture_entry(2), texture_entry(3), texture_entry(4), texture_entry(5), texture_entry(6), sampler_entry(7)],
        });
        let model_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics models model"), bind_group_layouts: &[Some(&frame_layout), Some(&material_layout)], immediate_size: 0 });
        let morph_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics models morphed"), bind_group_layouts: &[Some(&frame_layout), Some(&material_layout), Some(&morph_layout)], immediate_size: 0 });
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics models sky"), bind_group_layouts: &[Some(&frame_layout)], immediate_size: 0 });
        let ground_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics models ground"), bind_group_layouts: &[Some(&frame_layout), Some(&ground_layout)], immediate_size: 0 });

        let mask_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics models mask"), bind_group_layouts: &[], immediate_size: 0 });
        let skybox_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics skybox"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::FRAGMENT), cube_entry(1), cube_entry(2), sampler_entry(3)],
        });
        let skybox_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics skybox"), bind_group_layouts: &[Some(&frame_layout), Some(&skybox_group_layout)], immediate_size: 0 });
        let fixed_layouts = FixedLayouts { sky: sky_layout, ground: ground_pipeline_layout, mask: mask_layout, skybox: skybox_layout, depth_format, sample_count };
        let fixed = fixed_pipelines(device, &fixed_layouts, color_format, false);
        let factory = PipelineFactory { model_layout, morph_pipeline_layout, color_format, depth_format, sample_count };
        Pipelines { frame_layout, material_layout, ground_layout, skybox_group_layout, factory, fixed, hdr_fixed: None, mv_fixed: None, mv_hdr_fixed: None, fixed_layouts, list: Vec::new(), keys: Vec::new(), by_key: HashMap::new(), morph_layout, made: Vec::new() }
    }

    /// The fixed pipelines for the eye format, or the HDR target's (made on first use).
    pub(crate) fn fixed(&mut self, device: &wgpu::Device, hdr: bool) -> &FixedPipelines {
        if !hdr {
            return &self.fixed;
        }
        let layouts = &self.fixed_layouts;
        self.hdr_fixed.get_or_insert_with(|| fixed_pipelines(device, layouts, HDR_FORMAT, false))
    }

    /// The one-pass (multiview) fixed pipelines for the eye format or the HDR target (made on
    /// first use).
    pub(crate) fn fixed_mv(&mut self, device: &wgpu::Device, hdr: bool) -> &FixedPipelines {
        let layouts = &self.fixed_layouts;
        let format = if hdr { HDR_FORMAT } else { self.factory.color_format };
        let slot = if hdr { &mut self.mv_hdr_fixed } else { &mut self.mv_fixed };
        slot.get_or_insert_with(|| fixed_pipelines(device, layouts, format, true))
    }

    /// Makes the one-pass ground variant `bits` (on first use).
    pub(crate) fn ensure_ground_mv(&mut self, device: &wgpu::Device, hdr: bool, bits: usize) {
        let format = if hdr { HDR_FORMAT } else { self.factory.color_format };
        self.fixed_mv(device, hdr);
        let layouts = self.fixed_layouts.clone();
        let fixed = if hdr { self.mv_hdr_fixed.as_mut() } else { self.mv_fixed.as_mut() }.expect("made above");
        if fixed.grounds[bits].is_none() {
            fixed.grounds[bits] = Some(ground_pipeline(device, &layouts, format, bits, true));
        }
    }

    /// Makes the ground variant `bits` for the eye format or the HDR target (on first use).
    pub(crate) fn ensure_ground(&mut self, device: &wgpu::Device, hdr: bool, bits: usize) {
        let format = if hdr { HDR_FORMAT } else { self.factory.color_format };
        self.fixed(device, hdr);
        let layouts = self.fixed_layouts.clone();
        let fixed = if hdr { self.hdr_fixed.as_mut().expect("made above") } else { &mut self.fixed };
        if fixed.grounds[bits].is_none() {
            fixed.grounds[bits] = Some(ground_pipeline(device, &layouts, format, bits, false));
        }
    }

    /// The pipeline for a key (made on first use).
    pub(crate) fn get(&mut self, device: &wgpu::Device, key: PipelineKey) -> usize {
        if let Some(index) = self.by_key.get(&key) {
            return *index;
        }
        let pipeline = self.factory.create(device, key);
        self.made.push(key);
        self.insert(key, pipeline)
    }

    /// Adds a pipeline made elsewhere (unless one for the key exists); returns its index.
    pub(crate) fn insert(&mut self, key: PipelineKey, pipeline: wgpu::RenderPipeline) -> usize {
        if let Some(index) = self.by_key.get(&key) {
            return *index;
        }
        self.list.push(pipeline);
        self.keys.push(key);
        self.by_key.insert(key, self.list.len() - 1);
        self.list.len() - 1
    }

}

impl PipelineFactory {
    /// Makes the pipeline of a key.
    pub(crate) fn create(&self, device: &wgpu::Device, key: PipelineKey) -> wgpu::RenderPipeline {
        let a2c = key.alpha == MaterialAlphaMode::Mask && self.sample_count > 1 && !key.faded && key.stage == 0;
        let variant = Variant {
            skinned: key.skinned,
            mask: key.alpha == MaterialAlphaMode::Mask,
            a2c,
            blend: key.alpha == MaterialAlphaMode::Blend || key.faded,
            double_sided: key.double_sided,
            foliage: key.foliage,
            normal_map: key.normal_map,
            unlit: key.unlit,
            prepassed: key.stage == 2,
            slot_uv: key.slot_uv,
            uv1: key.uv1,
            morphed: key.morphed,
            local_lights: key.local_lights,
            shadows: key.shadows,
            image_light: key.image_light,
            tone: u32::from(key.tone),
            dither: key.dither,
        };
        let source = if key.multiview { super::multiview::multiview_source(&shader_source(&variant), "frame", super::multiview::FRAME_PER_EYE) } else { shader_source(&variant) };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics models model"), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let vertex_all = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Snorm8x4, 3 => Float32x2, 4 => Unorm8x4];
        let instance_attributes = wgpu::vertex_attr_array![5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 9 => Float16x4, 8 => Unorm8x4, 10 => Uint32];
        let skin_attributes = wgpu::vertex_attr_array![11 => Uint8x4, 12 => Unorm16x4];
        let wide_skin_attributes = wgpu::vertex_attr_array![11 => Uint16x4, 12 => Unorm16x4];
        let uv1_attributes = wgpu::vertex_attr_array![13 => Float32x2];
        let morph_attributes = wgpu::vertex_attr_array![14 => Uint32x2];
        let mut buffers = vec![
            wgpu::VertexBufferLayout { array_stride: VERTEX_BYTES, step_mode: wgpu::VertexStepMode::Vertex, attributes: &vertex_all },
            wgpu::VertexBufferLayout { array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance_attributes },
        ];
        if key.skinned {
            let (stride, attributes) = if key.wide_joints { (WIDE_SKIN_BYTES, &wide_skin_attributes[..]) } else { (SKIN_BYTES, &skin_attributes[..]) };
            buffers.push(wgpu::VertexBufferLayout { array_stride: stride, step_mode: wgpu::VertexStepMode::Vertex, attributes });
        }
        if key.uv1 {
            buffers.push(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &uv1_attributes });
        }
        if key.morphed {
            buffers.push(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Instance, attributes: &morph_attributes });
        }
        let blended = variant.blend;
        let front_face = if key.mirrored { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw };
        let cull_mode = match key.faces {
            1 => Some(wgpu::Face::Front),
            2 => Some(wgpu::Face::Back),
            _ if key.double_sided => None,
            _ => Some(wgpu::Face::Back),
        };
        let target = wgpu::ColorTargetState {
            format: if key.hdr { HDR_FORMAT } else { self.color_format },
            blend: blended.then_some(wgpu::BlendState {
                color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
                alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
            }),
            write_mask: if key.stage == 1 { wgpu::ColorWrites::empty() } else { wgpu::ColorWrites::ALL },
        };
        // Depth: written by the single pass and the pre-pass; the shading draw after the
        // pre-pass only compares (the same depth: the clip position is invariant).
        let (depth_write, depth_compare) = match key.stage {
            1 => (true, wgpu::CompareFunction::Less),
            2 => (false, wgpu::CompareFunction::LessEqual),
            _ => (!blended, wgpu::CompareFunction::Less),
        };
        if key.stage == 3 {
            // A shadow pass: depth only into the shadow map (no colour target; a fragment stage
            // only to test alpha), every face (thin leaves and open geometry cast from both
            // sides), a slope-scaled depth bias against acne.
            return device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("codebrix-hmd-graphics models shadow"),
                layout: Some(if key.morphed { &self.morph_pipeline_layout } else { &self.model_layout }),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &buffers },
                fragment: (key.alpha == MaterialAlphaMode::Mask).then_some(wgpu::FragmentState { module: &module, entry_point: Some("fs_shadow"), compilation_options: Default::default(), targets: &[] }),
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
            });
        }
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics models model"),
            layout: Some(if key.morphed { &self.morph_pipeline_layout } else { &self.model_layout }),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &buffers },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(if key.stage == 1 { "fs_depth" } else { "fs_main" }), compilation_options: Default::default(), targets: &[Some(target)] }),
            primitive: wgpu::PrimitiveState { cull_mode, front_face, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: self.depth_format, depth_write_enabled: Some(depth_write), depth_compare: Some(depth_compare), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: self.sample_count, mask: !0, alpha_to_coverage_enabled: a2c },
            multiview_mask: if key.multiview { super::multiview::both_views() } else { None },
            cache: None,
        })
    }
}

/// The shader constants of one variant.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Variant {
    pub(crate) skinned: bool,
    pub(crate) mask: bool,
    pub(crate) a2c: bool,
    pub(crate) blend: bool,
    pub(crate) double_sided: bool,
    pub(crate) foliage: bool,
    pub(crate) normal_map: bool,
    pub(crate) unlit: bool,
    pub(crate) prepassed: bool,
    pub(crate) slot_uv: bool,
    pub(crate) uv1: bool,
    pub(crate) morphed: bool,
    pub(crate) local_lights: bool,
    pub(crate) shadows: bool,
    pub(crate) image_light: bool,
    /// The tone operator fixed in the shader: 0 the frame's (read at run time), else the
    /// operator's number (tone.wgsl) + 1.
    pub(crate) tone: u32,
    /// A level-of-detail fade's dither is applied (the record's code).
    pub(crate) dither: bool,
}

/// The model shader with its variant's constants in front and its vertex entry point after:
/// `vs_main` takes the inputs the variant binds (the skin stream at locations 11 and 12, the
/// TEXCOORD_1 stream at 13, the record's morph weights at 14) and hands them to `transform`.
pub(crate) fn shader_source(v: &Variant) -> String {
    let flags = [("SKINNED", v.skinned), ("MASK", v.mask), ("A2C", v.a2c), ("BLEND", v.blend), ("DOUBLE_SIDED", v.double_sided), ("FOLIAGE", v.foliage), ("NORMAL_MAP", v.normal_map), ("UNLIT", v.unlit), ("PREPASSED", v.prepassed), ("SLOT_UV", v.slot_uv), ("UV1", v.uv1), ("MORPHED", v.morphed), ("LOCAL_LIGHTS", v.local_lights), ("SHADOWS", v.shadows), ("IMAGE_LIGHT", v.image_light), ("DITHER", v.dither)];
    let mut source = String::new();
    for (name, on) in flags {
        source.push_str(&format!("const {name}: bool = {on};\n"));
    }
    source.push_str(&format!("const TONE: u32 = {}u;\n", v.tone));
    source.push_str(MODEL_SHADER);
    let mut inputs = String::from("input: VertexInput, @builtin(vertex_index) vertex: u32");
    if v.skinned {
        inputs.push_str(", @location(11) joint_indices: vec4<u32>, @location(12) joint_weights: vec4<f32>");
    }
    if v.uv1 {
        inputs.push_str(", @location(13) uv1: vec2<f32>");
    }
    if v.morphed {
        inputs.push_str(", @location(14) morph: vec2<u32>");
    }
    if v.morphed {
        // The model's morph deltas, per vertex (absolute vertex index) and target: position then
        // normal (vec4 each), `morph.y` targets per vertex; the record's weights start at
        // `morph.x` in morph_weights.
        source.push_str(
            "\n@group(2) @binding(0) var<storage, read> morph_deltas: array<vec4<f32>>;\n\
             fn apply_morph(position: ptr<function, vec4<f32>>, normal: ptr<function, vec3<f32>>, morph: vec2<u32>, vertex: u32) {\n\
             \x20   for (var t = 0u; t < morph.y; t = t + 1u) {\n\
             \x20       let w = morph_weights[morph.x + t];\n\
             \x20       if (w != 0.0) {\n\
             \x20           let at = (vertex * morph.y + t) * 2u;\n\
             \x20           *position = vec4<f32>((*position).xyz + w * morph_deltas[at].xyz, 1.0);\n\
             \x20           *normal = *normal + w * morph_deltas[at + 1u].xyz;\n\
             \x20       }\n\
             \x20   }\n\
             }\n",
        );
    } else {
        source.push_str("\nfn apply_morph(position: ptr<function, vec4<f32>>, normal: ptr<function, vec3<f32>>, morph: vec2<u32>, vertex: u32) {}\n");
    }
    let arg = |on: bool, name: &str, none: &str| if on { name.to_string() } else { none.to_string() };
    source.push_str(&format!(
        "\n@vertex\nfn vs_main({inputs}) -> VertexOutput {{\n    return transform(input, {}, {}, {}, {}, vertex);\n}}\n",
        arg(v.skinned, "joint_indices", "vec4<u32>(0u)"),
        arg(v.skinned, "joint_weights", "vec4<f32>(0.0)"),
        arg(v.uv1, "uv1", "vec2<f32>(0.0)"),
        arg(v.morphed, "morph", "vec2<u32>(0u)")
    ));
    source
}

/// A sampler for a material: the glTF wrapping, always trilinear with the renderer's
/// anisotropy (forests need mipmaps in VR, whatever the file asks).
pub(crate) fn create_sampler(device: &wgpu::Device, info: &SamplerInfo, anisotropy: u16) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("codebrix-hmd-graphics models material"),
        address_mode_u: info.address_u,
        address_mode_v: info.address_v,
        address_mode_w: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        anisotropy_clamp: anisotropy.clamp(1, 16),
        ..Default::default()
    })
}

/// One material on the GPU.
pub(crate) struct GpuMaterial {
    pub(crate) bind_group: wgpu::BindGroup,
    pub(crate) alpha: MaterialAlphaMode,
    pub(crate) double_sided: bool,
    pub(crate) normal_map: bool,
    pub(crate) unlit: bool,
    /// The uniform block and its values (rewritten when a slot's transform is changed).
    pub(crate) uniform: wgpu::Buffer,
    pub(crate) floats: [f32; MATERIAL_FLOATS],
    /// Its slots have transforms or texture-coordinate sets of their own (the SLOT_UV variant).
    pub(crate) slot_uv: bool,
    /// A slot samples TEXCOORD_1.
    pub(crate) uses_uv1: bool,
    /// The textures bound now (base colour, metallic-roughness, normal, occlusion, emissive; the
    /// plain stand-ins where the slot is empty), the model's own ones, and its sampler: a slot's
    /// texture can be replaced at run time (C#: `Model.SetMaterialTexture`).
    pub(crate) bound: [Arc<GpuTexture>; 5],
    pub(crate) own: [Arc<GpuTexture>; 5],
    pub(crate) own_present: [bool; 5],
    pub(crate) sampler: wgpu::Sampler,
}

/// Floats of the material uniform block (layout: `Material` in model.wgsl).
pub(crate) const MATERIAL_FLOATS: usize = 64;

/// One primitive to draw.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GpuPrimitive {
    /// Index into the model's materials (the last one is the default material).
    pub(crate) material: usize,
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) base_vertex: i32,
    pub(crate) skinned: bool,
    /// Its mesh has morph targets (drawn with the MORPHED variant).
    pub(crate) morphed: bool,
    /// Mesh-space bounds centre (for sorting blended parts).
    pub(crate) center: glam::Vec3,
    /// Mesh-space bounds (for culling the parts of a single large instance).
    pub(crate) bounds: crate::bounds::Aabb,
}

/// One in-scene node with a mesh.
pub(crate) struct GpuMeshNode {
    pub(crate) node: usize,
    pub(crate) skin: Option<usize>,
    /// The node's mesh (for its morph targets and default weights).
    pub(crate) mesh: usize,
    pub(crate) primitives: Vec<GpuPrimitive>,
}

/// One model on the GPU.
pub(crate) struct GpuModel {
    pub(crate) data: ModelData,
    pub(crate) vertex_buffer: wgpu::Buffer,
    pub(crate) skin_buffer: Option<wgpu::Buffer>,
    pub(crate) index_buffer: wgpu::Buffer,
    pub(crate) index_format: wgpu::IndexFormat,
    pub(crate) materials: Vec<GpuMaterial>,
    pub(crate) mesh_nodes: Vec<GpuMeshNode>,
    pub(crate) rest_world: Vec<Mat4>,
    /// Rest-pose joint matrices per skin (rows, 12 floats per joint).
    pub(crate) rest_joints: Vec<Vec<f32>>,
    pub(crate) geometry_bytes: u64,
    /// Keeps the textures alive (shared through the renderer's cache).
    pub(crate) _textures: Vec<Arc<GpuTexture>>,
    /// The TEXCOORD_1 stream (8 bytes a vertex), when a primitive has one.
    pub(crate) uv1_buffer: Option<wgpu::Buffer>,
    /// The morph deltas (bind group of group 2) and the most targets of a mesh of the model,
    /// when a mesh has morph targets.
    pub(crate) morph: Option<(wgpu::BindGroup, u32)>,
    /// The skin stream holds 16-bit joint numbers.
    pub(crate) wide_joints: bool,
    /// Per node: where its mesh's morph weights start in an instance's weights (None: no morph
    /// targets), and how many weights an instance holds - the player's layout.
    pub(crate) morph_offsets: Vec<Option<usize>>,
    pub(crate) morph_count: usize,
}

/// The IEEE half-precision bits of a float (round to nearest; out of range: infinity).
pub(crate) fn f16_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xFF) as i32;
    let mantissa = bits & 0x7F_FFFF;
    if exponent == 0xFF {
        return sign | 0x7C00 | if mantissa != 0 { 0x200 } else { 0 };
    }
    let e = exponent - 127 + 15;
    if e >= 31 {
        return sign | 0x7C00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mantissa | 0x80_0000) >> (1 - e);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let rounded = ((e as u32) << 10 | (mantissa >> 13)) + ((mantissa >> 12) & 1);
    sign | rounded as u16
}

/// Two values as f16 in one 32-bit word (first in the low half), stored in an f32 slot.
pub(crate) fn pack_f16x2(a: f32, b: f32) -> f32 {
    f32::from_bits(u32::from(f16_bits(a)) | (u32::from(f16_bits(b)) << 16))
}

/// Appends a model vertex in the 32-byte GPU layout.
pub(crate) fn pack_vertex(v: &crate::data::ModelVertex, out: &mut Vec<u8>) {
    let snorm = |x: f32| ((x.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8;
    for p in v.position.to_array() {
        out.extend_from_slice(&p.to_le_bytes());
    }
    let n = v.normal.normalize_or_zero();
    out.extend_from_slice(&[snorm(n.x), snorm(n.y), snorm(n.z), 0]);
    let t = glam::Vec3::new(v.tangent[0], v.tangent[1], v.tangent[2]).normalize_or_zero();
    out.extend_from_slice(&[snorm(t.x), snorm(t.y), snorm(t.z), snorm(if v.tangent[3] < 0.0 { -1.0 } else { 1.0 })]);
    for uv in v.tex_coord0.to_array() {
        out.extend_from_slice(&uv.to_le_bytes());
    }
    out.extend_from_slice(&v.color.map(|c| ((u32::from(c) * 255 + 32767) / 65535) as u8));
}

/// Appends a skin vertex in the GPU layout: joint numbers as 8 bits (12 bytes) or, for a model
/// with a skin of more than 256 joints, 16 bits (16 bytes); then the weights as unorm16.
pub(crate) fn pack_skin(s: &crate::data::ModelSkinVertex, wide: bool, out: &mut Vec<u8>) {
    if wide {
        for j in s.joints {
            out.extend_from_slice(&j.to_le_bytes());
        }
    } else {
        out.extend_from_slice(&s.joints.map(|j| j.min(255) as u8));
    }
    for w in s.weights {
        out.extend_from_slice(&((w.clamp(0.0, 1.0) * 65535.0).round() as u16).to_le_bytes());
    }
}

/// Writes a matrix's top three rows (12 floats).
pub(crate) fn push_rows(out: &mut Vec<f32>, m: &Mat4) {
    let r0 = m.row(0);
    let r1 = m.row(1);
    let r2 = m.row(2);
    out.extend_from_slice(&[r0.x, r0.y, r0.z, r0.w, r1.x, r1.y, r1.z, r1.w, r2.x, r2.y, r2.z, r2.w]);
}

#[cfg(test)]
mod tests {
    use super::{Variant, f16_bits, shader_source};

    #[test]
    fn half_floats_round_trip_the_values_used() {
        assert_eq!(f16_bits(0.0), 0);
        assert_eq!(f16_bits(1.0), 0x3C00);
        assert_eq!(f16_bits(-2.0), 0xC000);
        assert_eq!(f16_bits(0.5), 0x3800);
        assert_eq!(f16_bits(65504.0), 0x7BFF);
        assert_eq!(f16_bits(1e9), 0x7C00);
        assert_eq!(f16_bits(0.1), 0x2E66);
    }

    /// Every shader variant the renderer can ask for parses and validates (naga, no GPU).
    #[test]
    fn every_shader_variant_validates() {
        for bits in 0..512u32 {
            let bit = |i: u32| bits & (1 << i) != 0;
            let variant = Variant { skinned: bit(0), mask: bit(1), a2c: bit(2), blend: bit(3), double_sided: bit(4), foliage: bit(5), normal_map: bit(6), unlit: bit(7), prepassed: bit(8), slot_uv: bits % 3 == 0, uv1: bits % 5 == 0, morphed: bits % 7 == 0, local_lights: bits % 2 == 1, shadows: (bits / 2) % 3 == 0, image_light: (bits / 3) % 2 == 1, tone: bits % 7, dither: bits % 11 == 0 };
            let source = shader_source(&variant);
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{variant:?}: {e:?}"));
        }
        for bits in 0..super::GROUND_VARIANTS {
            let source = super::ground_source(bits);
            let ground = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&ground).unwrap();
        }
        for (name, source) in [("glow", include_str!("../effects/glow.wgsl").to_string()), ("skybox", super::SKYBOX_SHADER.to_string()), ("tone", crate::render::post::tone_source()), ("bloom", include_str!("bloom.wgsl").to_string())] {
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        }
        let common = include_str!("../environment/environment_common.wgsl");
        for stage in [include_str!("../environment/equirect.wgsl"), include_str!("../environment/irradiance.wgsl"), include_str!("../environment/prefilter.wgsl"), include_str!("../environment/procedural_sky.wgsl"), include_str!("../environment/brdf_lut.wgsl")] {
            let source = format!("{common}\n{stage}");
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap();
        }
        for bits in 0..8u32 {
            let source = crate::meshes::renderer::mesh_shader_source(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty()).validate(&module).unwrap_or_else(|e| panic!("mesh {bits}: {e:?}"));
        }
    }
}
