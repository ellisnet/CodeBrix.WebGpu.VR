//! The HDR path: when HDR or bloom is on, each eye is drawn into a
//! half-float target (the shaders then write exposed LINEAR colour, tone operator 5), bloom (if
//! on) is added to it, and a full-screen pass maps it with the scene's tone operator into the
//! eye texture (whose sRGB format encodes it). Off (the default) nothing of this exists: the
//! shaders tone-map as they write the eye texture directly.
//!
//! Bloom is the WebPlatform bloom (its shader unchanged): a bright pass with a soft knee into a
//! half-size level, 13-tap downsamples into smaller levels, 3 x 3 tent upsamples added back up
//! the chain, the largest added to the scene. Per eye; the chain's textures are shared by both
//! eyes (the left eye's chain is complete before the right eye's starts).

use super::gpu::HDR_FORMAT;
use crate::settings::ToneMapOperator;

/// Bloom on the HDR path (C#: `BloomSettings`, the same fields and defaults). Setting it puts the
/// scene on the HDR path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BloomSettings {
    /// The brightness (largest of red, green, blue, linear and exposed) above which a pixel
    /// blooms. Default 1.5.
    pub threshold: f32,
    /// How softly bloom starts, 0 (hard) to 1, as a fraction of the threshold. Default 0.25.
    pub soft_knee: f32,
    /// How strongly the halo is added back; 0 draws nothing. Default 0.8.
    pub intensity: f32,
    /// The halo's reach as levels of the chain (1 to 8; each doubles it). Default 6.
    pub radius: u32,
}

impl Default for BloomSettings {
    fn default() -> BloomSettings {
        BloomSettings { threshold: 1.5, soft_knee: 0.25, intensity: 0.8, radius: 6 }
    }
}

const SLOT: u64 = 256;
const MAX_LEVELS: u32 = 8;

const TONE_SHADER: &str = r#"
@group(0) @binding(0) var<uniform> tone: vec4<f32>;
@group(0) @binding(1) var hdr: texture_2d<f32>;
@group(0) @binding(2) var hdr_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

// tone.x: the operator (tone.wgsl); zw: 1 / the HDR target's size.
@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(hdr, hdr_sampler, position.xy * tone.zw, 0.0).rgb;
    return vec4<f32>(tone_operator(c, u32(tone.x + 0.5)), 1.0);
}
"#;

/// The textures of one eye-target size.
struct Targets {
    size: (u32, u32),
    /// 1, or 2 for a one-pass (multiview) frame: each eye in its own layer.
    layers: u32,
    /// The single-sample HDR picture (the pass's target, or its resolve target with MSAA): the
    /// whole texture (a 2D view, or a 2D-array view of both layers) and each layer's 2D view.
    hdr: wgpu::TextureView,
    hdr_layers: Vec<wgpu::TextureView>,
    /// The multisampled HDR target (MSAA only).
    msaa: Option<wgpu::TextureView>,
    /// The bloom chain (half size and down), made with bloom.
    levels: Vec<(wgpu::TextureView, (u32, u32))>,
}

/// The post pass's pipelines and targets.
pub(crate) struct PostProcess {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    tone: wgpu::RenderPipeline,
    /// Bright, down, up (added), made with the first bloom.
    bloom: Option<[wgpu::RenderPipeline; 3]>,
    uniforms: wgpu::Buffer,
    targets: Option<Targets>,
    sample_count: u32,
}

fn pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, source: &str, entry: &str, format: wgpu::TextureFormat, additive: bool) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics post"), source: wgpu::ShaderSource::Wgsl(source.into()) });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics post"), bind_group_layouts: &[Some(layout)], immediate_size: 0 });
    let blend = additive.then_some(wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("codebrix-hmd-graphics post"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn target(device: &wgpu::Device, size: (u32, u32), samples: u32, label: &str) -> wgpu::TextureView {
    target_layers(device, size, samples, label, 1).0
}

/// A target of `layers` layers: the whole texture's view (2D-array for 2 layers) and each
/// layer's 2D view.
fn target_layers(device: &wgpu::Device, size: (u32, u32), samples: u32, label: &str, layers: u32) -> (wgpu::TextureView, Vec<wgpu::TextureView>) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: size.0.max(1), height: size.1.max(1), depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if samples == 1 { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() },
        view_formats: &[],
    });
    let whole = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(if layers > 1 { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 }), ..Default::default() });
    let each = (0..layers).map(|layer| texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() })).collect();
    (whole, each)
}

/// The WGSL source of the tone pass.
pub(crate) fn tone_source() -> String {
    format!("{TONE_SHADER}\n{}", include_str!("tone.wgsl"))
}

impl PostProcess {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, eye_format: wgpu::TextureFormat, sample_count: u32) -> PostProcess {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics post"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(32) }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics post"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let tone = pipeline(device, &layout, &tone_source(), "fs_main", eye_format, false);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics post"), size: SLOT * (2 * MAX_LEVELS as u64 + 2), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        PostProcess { device: device.clone(), queue: queue.clone(), layout, sampler, tone, bloom: None, uniforms, targets: None, sample_count }
    }

    /// The HDR target the eye pass draws into: (attachment, resolve target), for a texture of
    /// `size`; makes the targets (and the bloom chain with `bloom`) when the size changed.
    pub(crate) fn scene_target(&mut self, size: (u32, u32), bloom: Option<&BloomSettings>) -> (wgpu::TextureView, Option<wgpu::TextureView>) {
        self.scene_target_layers(size, bloom, 1)
    }

    /// [`PostProcess::scene_target`] for `layers` eyes in one texture (2: a one-pass frame; the
    /// views are 2D-array views of both layers).
    pub(crate) fn scene_target_layers(&mut self, size: (u32, u32), bloom: Option<&BloomSettings>, layers: u32) -> (wgpu::TextureView, Option<wgpu::TextureView>) {
        let levels_wanted = bloom.map_or(0, |b| b.radius.clamp(1, MAX_LEVELS));
        if self.targets.as_ref().is_none_or(|t| t.size != size || t.layers != layers || (levels_wanted > 0 && t.levels.is_empty())) {
            let (hdr, hdr_layers) = target_layers(&self.device, size, 1, "codebrix-hmd-graphics HDR scene", layers);
            let msaa = (self.sample_count > 1).then(|| target_layers(&self.device, size, self.sample_count, "codebrix-hmd-graphics HDR multisample", layers).0);
            let mut levels = Vec::new();
            if levels_wanted > 0 {
                let mut s = size;
                for _ in 0..MAX_LEVELS {
                    s = ((s.0 / 2).max(1), (s.1 / 2).max(1));
                    if s.0 < 2 || s.1 < 2 {
                        break;
                    }
                    levels.push((target(&self.device, s, 1, "codebrix-hmd-graphics bloom level"), s));
                }
            }
            self.targets = Some(Targets { size, layers, hdr, hdr_layers, msaa, levels });
        }
        let t = self.targets.as_ref().expect("made above");
        match &t.msaa {
            Some(msaa) => (msaa.clone(), Some(t.hdr.clone())),
            None => (t.hdr.clone(), None),
        }
    }

    fn group(&self, source: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics post"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.uniforms, offset: 0, size: wgpu::BufferSize::new(32) }) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn step(encoder: &mut wgpu::CommandEncoder, pipeline: &wgpu::RenderPipeline, group: &wgpu::BindGroup, slot: u64, target: &wgpu::TextureView, load: bool, viewport: Option<(u32, u32)>, timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-graphics post"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: if load { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) }, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: timestamps,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some((w, h)) = viewport {
            pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[(slot * SLOT) as u32]);
        pass.draw(0..3, 0..1);
    }

    /// After an eye's HDR pass: bloom (if on) into the HDR picture, then the tone pass into
    /// `eye_target` within `viewport`. `timestamps`' end index is written at the end of the tone
    /// pass (the right eye's timing ends there).
    pub(crate) fn finish(&mut self, encoder: &mut wgpu::CommandEncoder, eye_target: &wgpu::TextureView, viewport: (u32, u32), operator: ToneMapOperator, bloom: Option<&BloomSettings>, timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        self.finish_layer(encoder, eye_target, viewport, operator, bloom, timestamps, 0);
    }

    /// [`PostProcess::finish`] for layer `layer` of a one-pass frame's HDR target (each eye's
    /// bloom and tone pass run on its own layer; the bloom chain is reused eye after eye).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_layer(&mut self, encoder: &mut wgpu::CommandEncoder, eye_target: &wgpu::TextureView, viewport: (u32, u32), operator: ToneMapOperator, bloom: Option<&BloomSettings>, timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>, layer: usize) {
        let Some(t) = &self.targets else {
            return;
        };
        let size = t.size;
        let hdr = t.hdr_layers.get(layer).unwrap_or(&t.hdr).clone();
        let levels: Vec<(wgpu::TextureView, (u32, u32))> = t.levels.clone();
        // Uniform slots: 0 the tone pass; then the bright pass, the downsamples, the upsamples,
        // the composite.
        let mut slots: Vec<[f32; 8]> = vec![[super::models::tone_code(operator), 0.0, 1.0 / size.0 as f32, 1.0 / size.1 as f32, 0.0, 0.0, 0.0, 0.0]];
        let bloom = bloom.filter(|b| b.intensity > 0.0 && !levels.is_empty());
        if let Some(b) = bloom {
            let n = (b.radius.clamp(1, MAX_LEVELS) as usize).min(levels.len());
            let texel = |s: (u32, u32)| [1.0 / s.0 as f32, 1.0 / s.1 as f32];
            let source_sizes: Vec<(u32, u32)> = std::iter::once(size).chain(levels.iter().map(|l| l.1)).collect();
            // Bright: the scene -> level 0; down: level i-1 -> level i.
            for i in 0..n {
                let (src, dst) = (texel(source_sizes[i]), texel(levels[i].1));
                slots.push([b.threshold, b.soft_knee, 1.0, 0.0, src[0], src[1], dst[0], dst[1]]);
            }
            // Up: level i -> level i-1 (added), for i = n-1 .. 1; then level 0 -> the scene.
            for i in (1..n).rev() {
                let (src, dst) = (texel(levels[i].1), texel(levels[i - 1].1));
                slots.push([b.threshold, b.soft_knee, 1.0, 0.0, src[0], src[1], dst[0], dst[1]]);
            }
            let (src, dst) = (texel(levels[0].1), texel(size));
            slots.push([b.threshold, b.soft_knee, b.intensity / n as f32, 0.0, src[0], src[1], dst[0], dst[1]]);
            let mut bytes = vec![0u8; slots.len() * SLOT as usize];
            for (k, s) in slots.iter().enumerate() {
                bytes[k * SLOT as usize..k * SLOT as usize + 32].copy_from_slice(bytemuck::cast_slice(s));
            }
            self.queue.write_buffer(&self.uniforms, 0, &bytes);
            if self.bloom.is_none() {
                let source = include_str!("bloom.wgsl");
                self.bloom = Some([pipeline(&self.device, &self.layout, source, "fs_bright", HDR_FORMAT, false), pipeline(&self.device, &self.layout, source, "fs_down", HDR_FORMAT, false), pipeline(&self.device, &self.layout, source, "fs_up", HDR_FORMAT, true)]);
            }
            let [bright, down, up] = self.bloom.as_ref().expect("made above");
            let mut slot = 1u64;
            for i in 0..n {
                let source = if i == 0 { &hdr } else { &levels[i - 1].0 };
                Self::step(encoder, if i == 0 { bright } else { down }, &self.group(source), slot, &levels[i].0, false, None, None);
                slot += 1;
            }
            for i in (1..n).rev() {
                Self::step(encoder, up, &self.group(&levels[i].0), slot, &levels[i - 1].0, true, None, None);
                slot += 1;
            }
            Self::step(encoder, up, &self.group(&levels[0].0), slot, &hdr, true, None, None);
        } else {
            let mut bytes = vec![0u8; 32];
            bytes.copy_from_slice(bytemuck::cast_slice(&slots[0]));
            self.queue.write_buffer(&self.uniforms, 0, &bytes);
        }
        let timestamps = timestamps.map(|t| wgpu::RenderPassTimestampWrites { beginning_of_pass_write_index: None, ..t });
        Self::step(encoder, &self.tone, &self.group(&hdr), 0, eye_target, false, Some(viewport), timestamps);
    }
}
