//! The environment baker: every pass is a full-screen triangle into one face (array layer) and
//! mip of a six-layer RGBA16Float texture:
//! 1. radiance mip 0 from the panorama (equirectangular, sampled at the level of detail that
//!    matches the cube's texel size) or from the analytic sky; then its mip chain (a box blit per
//!    mip and face);
//! 2. irradiance: every texel of one small radiance mip, weighted by solid angle and cosine;
//! 3. prefiltered specular: mip m = GGX roughness m / (levels - 1), filtered importance sampling.
//!
//! The BRDF table (128 x 128, RG16Float) is rendered once, with the first environment.

use glam::{Vec3, Vec4};

use super::{EnvironmentInfo, EnvironmentOptions, FloatImage, ProceduralSkyOptions};
use crate::color4::Color4;
use crate::render::gpu::f16_bits;

const CUBE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const LUT_SIZE: u32 = 128;
/// One dynamic-offset slot of the bake uniforms.
const SLOT: u64 = 256;
/// The bake uniforms' bytes (face, count, level, size, then four vec4).
const BAKE_BYTES: u64 = 80;

const COMMON: &str = include_str!("environment_common.wgsl");

/// The sizes the options resolve to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sizes {
    pub(crate) cube: u32,
    pub(crate) irradiance: u32,
    pub(crate) irradiance_source: u32,
    pub(crate) prefiltered: u32,
    pub(crate) prefiltered_levels: u32,
    pub(crate) samples: u32,
}

fn log2(value: u32) -> u32 {
    31 - value.max(1).leading_zeros()
}

/// Clamps and rounds the options for a device whose 2D textures may be `max_dimension` wide.
pub(crate) fn resolve(options: &EnvironmentOptions, max_dimension: u32) -> Sizes {
    let limit = 1 << log2(max_dimension.clamp(16, 4096));
    let cube = options.cube_size.clamp(16, 4096).next_power_of_two().min(limit);
    let irradiance = options.irradiance_size.clamp(4, 128).next_power_of_two();
    let source = options.irradiance_source_size.clamp(4, 64).next_power_of_two().min(cube);
    let prefiltered = if options.prefiltered_size == 0 { (cube / 2).clamp(16, 256) } else { options.prefiltered_size.clamp(16, 4096).next_power_of_two() };
    let prefiltered = prefiltered.min(cube);
    let levels = options.prefiltered_mip_levels.clamp(2, 8).min(log2(prefiltered).saturating_sub(1));
    let samples = options.specular_sample_count.clamp(8, 4096);
    Sizes { cube, irradiance, irradiance_source: source, prefiltered, prefiltered_levels: levels.max(2), samples }
}

fn rgb(color: Color4) -> Vec3 {
    Vec3::new(color.r, color.g, color.b)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The sky shader's uniforms (seven vec4) from the options.
pub(crate) fn pack_sky(sky: &ProceduralSkyOptions) -> [Vec4; 7] {
    let haze = ((sky.turbidity - 1.0) / 9.0).clamp(0.0, 1.0);
    let up = if sky.up.length_squared() > 0.0 { sky.up.normalize() } else { Vec3::Y };
    let to_sun = if sky.sun_direction.length_squared() > 0.0 { -sky.sun_direction.normalize() } else { up };
    let radius = sky.sun_angular_radius.clamp(0.002, 0.2);
    let solid_angle = 2.0 * std::f32::consts::PI * (1.0 - radius.cos());
    let disc_radiance = sky.sun_intensity.max(0.0) * std::f32::consts::PI / solid_angle;
    let zenith = rgb(sky.zenith_color).lerp(rgb(sky.horizon_color), haze * 0.35);
    let glow = sky.sun_glow.max(0.0);
    [
        zenith.extend(0.0),
        rgb(sky.horizon_color).extend(lerp(8.0, 1.6, haze)),
        rgb(sky.ground_color).extend(0.0),
        to_sun.extend(radius),
        rgb(sky.sun_color).extend(disc_radiance),
        Vec4::new(glow * lerp(6.0, 2.0, haze), lerp(1200.0, 150.0, haze), glow * lerp(0.25, 0.8, haze), lerp(12.0, 3.0, haze)),
        up.extend(sky.intensity.max(0.0)),
    ]
}

/// A panorama as RGBA16Float texels: negatives and NaN to 0, large values to the half maximum.
pub(crate) fn to_half_rgba(image: &FloatImage) -> Vec<u8> {
    let one = f16_bits(1.0).to_le_bytes();
    let mut bytes = Vec::with_capacity(image.width() as usize * image.height() as usize * 8);
    for pixel in image.pixels().chunks_exact(3) {
        for &value in pixel {
            let v = if value > 0.0 { value.min(65504.0) } else { 0.0 };
            bytes.extend_from_slice(&f16_bits(v).to_le_bytes());
        }
        bytes.extend_from_slice(&one);
    }
    bytes
}

/// Halves an image (2 x 2 box; an odd last row or column folds into the previous one).
pub(crate) fn halve(image: &FloatImage) -> FloatImage {
    let width = (image.width() / 2).max(1) as usize;
    let height = (image.height() / 2).max(1) as usize;
    let (sw, sh) = (image.width() as usize, image.height() as usize);
    let source = image.pixels();
    let mut target = vec![0f32; width * height * 3];
    for y in 0..height {
        let (y0, y1) = ((y * 2).min(sh - 1), (y * 2 + 1).min(sh - 1));
        for x in 0..width {
            let (x0, x1) = ((x * 2).min(sw - 1), (x * 2 + 1).min(sw - 1));
            for c in 0..3 {
                let at = |row: usize, column: usize| source[(row * sw + column) * 3 + c];
                target[(y * width + x) * 3 + c] = 0.25 * (at(y0, x0) + at(y0, x1) + at(y1, x0) + at(y1, x1));
            }
        }
    }
    FloatImage::new(width as u32, height as u32, target).expect("the halved size")
}

/// A baked environment on the GPU.
pub(crate) struct GpuEnvironment {
    pub(crate) info: EnvironmentInfo,
    pub(crate) radiance: wgpu::TextureView,
    pub(crate) irradiance: wgpu::TextureView,
    pub(crate) prefiltered: wgpu::TextureView,
    /// Bytes on the GPU (all three cubes with their mips).
    pub(crate) bytes: u64,
}

/// The baker's pipelines (made on first use) and the BRDF table.
pub(crate) struct EnvironmentBaker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    stages: Vec<(&'static str, wgpu::BindGroupLayout, wgpu::RenderPipeline)>,
    linear_clamp: wgpu::Sampler,
    repeat_clamp: wgpu::Sampler,
    pub(crate) brdf_lut: Option<wgpu::TextureView>,
}

fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None }
}

fn bake_uniform() -> wgpu::BindGroupLayoutEntry {
    layout_entry(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(BAKE_BYTES) })
}

fn texture(dimension: wgpu::TextureViewDimension, filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: dimension, multisampled: false }
}

fn bake_bytes(face: u32, count: u32, level: u32, size: u32, a: Vec4) -> Vec<u8> {
    let mut out = Vec::with_capacity(SLOT as usize);
    for v in [face, count, level, size] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [a, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO] {
        out.extend_from_slice(bytemuck::cast_slice(&v.to_array()));
    }
    out.resize(SLOT as usize, 0);
    out
}

fn cube_texture(device: &wgpu::Device, size: u32, mips: u32, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 6 },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CUBE_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn face_view(texture: &wgpu::Texture, face: u32, level: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_mip_level: level, mip_level_count: Some(1), base_array_layer: face, array_layer_count: Some(1), ..Default::default() })
}

fn cube_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

/// A full-screen triangle into `target`.
fn draw(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, offsets: &[u32], target: &wgpu::TextureView) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("codebrix-hmd-graphics environment bake"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, group, offsets);
    pass.draw(0..3, 0..1);
}

impl EnvironmentBaker {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> EnvironmentBaker {
        let sampler = |u: wgpu::AddressMode, label: &str| {
            device.create_sampler(&wgpu::SamplerDescriptor { label: Some(label), address_mode_u: u, address_mode_v: wgpu::AddressMode::ClampToEdge, address_mode_w: wgpu::AddressMode::ClampToEdge, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() })
        };
        EnvironmentBaker { device: device.clone(), queue: queue.clone(), stages: Vec::new(), linear_clamp: sampler(wgpu::AddressMode::ClampToEdge, "codebrix-hmd-graphics environment"), repeat_clamp: sampler(wgpu::AddressMode::Repeat, "codebrix-hmd-graphics panorama"), brdf_lut: None }
    }

    /// The sampler the image light and the skybox sample the cubes with.
    pub(crate) fn sampler(&self) -> &wgpu::Sampler {
        &self.linear_clamp
    }

    /// The pipeline of a stage (made on first use): its source and its bindings after the bake
    /// uniforms.
    fn stage(&mut self, name: &'static str, format: wgpu::TextureFormat) -> usize {
        if let Some(i) = self.stages.iter().position(|s| s.0 == name) {
            return i;
        }
        let (source, entries): (String, Vec<wgpu::BindGroupLayoutEntry>) = match name {
            "equirect" => (format!("{COMMON}\n{}", include_str!("equirect.wgsl")), vec![bake_uniform(), layout_entry(1, texture(wgpu::TextureViewDimension::D2, true)), layout_entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))]),
            "sky" => (format!("{COMMON}\n{}", include_str!("procedural_sky.wgsl")), vec![bake_uniform(), layout_entry(1, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None })]),
            "irradiance" => (format!("{COMMON}\n{}", include_str!("irradiance.wgsl")), vec![bake_uniform(), layout_entry(1, texture(wgpu::TextureViewDimension::D2Array, false))]),
            "prefilter" => (format!("{COMMON}\n{}", include_str!("prefilter.wgsl")), vec![bake_uniform(), layout_entry(1, texture(wgpu::TextureViewDimension::Cube, true)), layout_entry(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))]),
            "brdf" => (format!("{COMMON}\n{}", include_str!("brdf_lut.wgsl")), vec![bake_uniform()]),
            _ => (include_str!("mipmap.wgsl").to_string(), vec![layout_entry(0, texture(wgpu::TextureViewDimension::D2, true)), layout_entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering))]),
        };
        let device = &self.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(name), entries: &entries });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(name), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(name), source: wgpu::ShaderSource::Wgsl(source.into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(name),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.stages.push((name, layout, pipeline));
        self.stages.len() - 1
    }

    /// The BRDF table's view (rendered on first use).
    pub(crate) fn brdf_lut(&mut self) -> wgpu::TextureView {
        if let Some(lut) = &self.brdf_lut {
            return lut.clone();
        }
        let format = wgpu::TextureFormat::Rg16Float;
        let stage = self.stage("brdf", format);
        let lut = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("codebrix-hmd-graphics BRDF table"),
            size: wgpu::Extent3d { width: LUT_SIZE, height: LUT_SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = lut.create_view(&wgpu::TextureViewDescriptor::default());
        let uniforms = self.uniforms(&[bake_bytes(0, 0, 0, LUT_SIZE, Vec4::ZERO)]);
        let (_, layout, pipeline) = &self.stages[stage];
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("brdf"), layout, entries: &[self.bake_entry(&uniforms)] });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        draw(&mut encoder, pipeline, &group, &[0], &view);
        self.queue.submit([encoder.finish()]);
        self.brdf_lut = Some(view.clone());
        view
    }

    fn uniforms(&self, slots: &[Vec<u8>]) -> wgpu::Buffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics bake"), size: SLOT * slots.len().max(1) as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&buffer, 0, &slots.concat());
        buffer
    }

    fn bake_entry<'a>(&self, uniforms: &'a wgpu::Buffer) -> wgpu::BindGroupEntry<'a> {
        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: uniforms, offset: 0, size: wgpu::BufferSize::new(BAKE_BYTES) }) }
    }

    /// Box-filters mips 1.. of every layer of `texture` from the mip above.
    fn mip_chain(&mut self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, format: wgpu::TextureFormat) {
        let stage = self.stage("mipmap", format);
        let (_, layout, pipeline) = &self.stages[stage];
        for layer in 0..texture.depth_or_array_layers() {
            for level in 1..texture.mip_level_count() {
                let source = face_view(texture, layer, level - 1);
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mipmap"),
                    layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.linear_clamp) }],
                });
                draw(encoder, pipeline, &group, &[], &face_view(texture, layer, level));
            }
        }
    }

    /// Bakes an environment from a linear panorama.
    pub(crate) fn from_panorama(&mut self, image: &FloatImage, options: &EnvironmentOptions) -> GpuEnvironment {
        let max = self.device.limits().max_texture_dimension_2d;
        let sizes = resolve(options, max);
        let max_width = options.max_source_width.max(16).min(max);
        let mut halved: Option<FloatImage> = None;
        loop {
            let current = halved.as_ref().unwrap_or(image);
            if current.width() <= max_width && current.height() <= max_width {
                break;
            }
            halved = Some(halve(current));
        }
        let image = halved.as_ref().unwrap_or(image);
        let mips = log2(image.width().max(image.height())) + 1;
        let panorama = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("codebrix-hmd-graphics panorama"),
            size: wgpu::Extent3d { width: image.width(), height: image.height(), depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CUBE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &panorama, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &to_half_rgba(image),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(image.width() * 8), rows_per_image: Some(image.height()) },
            wgpu::Extent3d { width: image.width(), height: image.height(), depth_or_array_layers: 1 },
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.mip_chain(&mut encoder, &panorama, CUBE_FORMAT);
        let lod = (image.width() as f32 / (4.0 * sizes.cube as f32)).log2().max(0.0);
        let stage = self.stage("equirect", CUBE_FORMAT);
        let panorama_view = panorama.create_view(&wgpu::TextureViewDescriptor::default());
        let uniforms = self.uniforms(&(0..6).map(|face| bake_bytes(face, 0, 0, sizes.cube, Vec4::new(lod, 0.0, 0.0, 0.0))).collect::<Vec<_>>());
        let (_, layout, _) = &self.stages[stage];
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("equirect"),
            layout,
            entries: &[self.bake_entry(&uniforms), wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&panorama_view) }, wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.repeat_clamp) }],
        });
        self.build(encoder, sizes, false, stage, group)
    }

    /// Bakes the analytic sky.
    pub(crate) fn from_sky(&mut self, sky: &ProceduralSkyOptions, options: &EnvironmentOptions) -> GpuEnvironment {
        let sizes = resolve(options, self.device.limits().max_texture_dimension_2d);
        let stage = self.stage("sky", CUBE_FORMAT);
        let sky_buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics procedural sky"), size: 112, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&sky_buffer, 0, bytemuck::cast_slice(&pack_sky(sky).map(|v| v.to_array())));
        let uniforms = self.uniforms(&(0..6).map(|face| bake_bytes(face, 0, 0, sizes.cube, Vec4::ZERO)).collect::<Vec<_>>());
        let (_, layout, _) = &self.stages[stage];
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("sky"), layout, entries: &[self.bake_entry(&uniforms), wgpu::BindGroupEntry { binding: 1, resource: sky_buffer.as_entire_binding() }] });
        let encoder = self.device.create_command_encoder(&Default::default());
        self.build(encoder, sizes, true, stage, group)
    }

    /// The three cubes from a mip-0 source (`stage` with `group`: its six faces at offsets 0..5).
    fn build(&mut self, mut encoder: wgpu::CommandEncoder, sizes: Sizes, procedural: bool, source_stage: usize, source_group: wgpu::BindGroup) -> GpuEnvironment {
        let radiance_mips = log2(sizes.cube) + 1;
        let radiance = cube_texture(&self.device, sizes.cube, radiance_mips, "codebrix-hmd-graphics environment radiance");
        let irradiance = cube_texture(&self.device, sizes.irradiance, 1, "codebrix-hmd-graphics environment irradiance");
        let prefiltered = cube_texture(&self.device, sizes.prefiltered, sizes.prefiltered_levels, "codebrix-hmd-graphics environment prefiltered");
        // 1. Radiance mip 0, then its chain.
        for face in 0..6u32 {
            let pipeline = &self.stages[source_stage].2;
            draw(&mut encoder, pipeline, &source_group, &[(face as u64 * SLOT) as u32], &face_view(&radiance, face, 0));
        }
        self.mip_chain(&mut encoder, &radiance, CUBE_FORMAT);
        // 2. Irradiance.
        let source_level = log2(sizes.cube) - log2(sizes.irradiance_source);
        let mut slots: Vec<Vec<u8>> = (0..6).map(|face| bake_bytes(face, sizes.irradiance_source, source_level, sizes.irradiance, Vec4::ZERO)).collect();
        // 3. Prefiltered mips.
        let last_level = (radiance_mips - 1) as f32;
        let match_level = (sizes.cube as f32 / sizes.prefiltered as f32).log2();
        for level in 0..sizes.prefiltered_levels {
            let size = (sizes.prefiltered >> level).max(1);
            let roughness = level as f32 / (sizes.prefiltered_levels - 1) as f32;
            for face in 0..6u32 {
                slots.push(bake_bytes(face, sizes.samples, level, size, Vec4::new(roughness, sizes.cube as f32, last_level, match_level)));
            }
        }
        let uniforms = self.uniforms(&slots);
        let irradiance_stage = self.stage("irradiance", CUBE_FORMAT);
        let prefilter_stage = self.stage("prefilter", CUBE_FORMAT);
        let array_view = radiance.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), array_layer_count: Some(6), ..Default::default() });
        let radiance_cube = cube_view(&radiance);
        let irradiance_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("irradiance"), layout: &self.stages[irradiance_stage].1, entries: &[self.bake_entry(&uniforms), wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&array_view) }] });
        let prefilter_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("prefilter"),
            layout: &self.stages[prefilter_stage].1,
            entries: &[self.bake_entry(&uniforms), wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&radiance_cube) }, wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.linear_clamp) }],
        });
        for face in 0..6u32 {
            draw(&mut encoder, &self.stages[irradiance_stage].2, &irradiance_group, &[(face as u64 * SLOT) as u32], &face_view(&irradiance, face, 0));
        }
        let mut slot = 6u64;
        for level in 0..sizes.prefiltered_levels {
            for face in 0..6u32 {
                draw(&mut encoder, &self.stages[prefilter_stage].2, &prefilter_group, &[(slot * SLOT) as u32], &face_view(&prefiltered, face, level));
                slot += 1;
            }
        }
        self.queue.submit([encoder.finish()]);
        let cube_bytes = |size: u32, mips: u32| (0..mips).map(|m| u64::from((size >> m).max(1)).pow(2) * 8 * 6).sum::<u64>();
        GpuEnvironment {
            info: EnvironmentInfo { size: sizes.cube, irradiance_size: sizes.irradiance, prefiltered_size: sizes.prefiltered, prefiltered_mip_levels: sizes.prefiltered_levels, is_procedural: procedural },
            radiance: radiance_cube,
            irradiance: cube_view(&irradiance),
            prefiltered: cube_view(&prefiltered),
            bytes: cube_bytes(sizes.cube, radiance_mips) + cube_bytes(sizes.irradiance, 1) + cube_bytes(sizes.prefiltered, sizes.prefiltered_levels),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FloatImage, halve, resolve, to_half_rgba};
    use crate::environment::EnvironmentOptions;

    #[test]
    fn the_default_options_resolve_to_the_webplatform_sizes() {
        let s = resolve(&EnvironmentOptions::default(), 8192);
        assert_eq!((s.cube, s.irradiance, s.irradiance_source, s.prefiltered, s.prefiltered_levels, s.samples), (512, 32, 32, 256, 6, 128));
        let small = resolve(&EnvironmentOptions { cube_size: 20, prefiltered_mip_levels: 8, ..EnvironmentOptions::default() }, 8192);
        assert_eq!((small.cube, small.prefiltered, small.prefiltered_levels), (32, 16, 3));
    }

    #[test]
    fn halving_averages_and_half_floats_clamp() {
        let image = FloatImage::new(2, 2, vec![1.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 4.0, 4.0, 4.0]).unwrap();
        assert_eq!(halve(&image).pixels(), &[2.0, 2.0, 2.0]);
        let bytes = to_half_rgba(&FloatImage::new(1, 1, vec![-1.0, f32::NAN, 1.0e9]).unwrap());
        assert_eq!(bytes, [0, 0, 0, 0, 0xFF, 0x7B, 0x00, 0x3C]);
    }
}
