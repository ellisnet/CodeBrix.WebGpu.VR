//! Glow layers: the WebPlatform `GlowLayer`'s types and look, retained and drawn in both eyes.

use glam::{Vec2, Vec3, Vec4};

use crate::ids::{GlowLayerId, Slots};
use crate::render::gpu::HDR_FORMAT;
use crate::settings::EyeCamera;

/// A glow's pulse (C#: `GlowPulse`): a raised cosine between full and `1 - depth` strength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowPulse {
    /// Cycles per second.
    pub rate: f32,
    /// How deep the trough is, 0 (none) to 1 (to dark).
    pub depth: f32,
    /// Where in its cycle the pulse starts, in cycles.
    pub phase: f32,
}

/// One soft glow (C#: `Glow`): round, brightest at its centre, falling smoothly to nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// Its centre, world space.
    pub position: Vec3,
    /// Its width in metres (0 draws nothing).
    pub size: f32,
    /// Its linear colour.
    pub color: Vec3,
    /// A multiplier of its colour (0 draws nothing; above the bloom threshold it blooms on the
    /// HDR path).
    pub intensity: f32,
    /// Its pulse, evaluated on the GPU from the scene time.
    pub pulse: Option<GlowPulse>,
}

impl Glow {
    /// A glow without a pulse.
    pub fn new(position: Vec3, size: f32, color: Vec3, intensity: f32) -> Glow {
        Glow { position, size, color, intensity, pulse: None }
    }

    /// The glow with a pulse.
    pub fn with_pulse(self, pulse: GlowPulse) -> Glow {
        Glow { pulse: Some(pulse), ..self }
    }

    /// The shader's instance record: position + size, colour + opacity, intensity + pulse.
    fn record(&self) -> [f32; 12] {
        let p = self.pulse.unwrap_or(GlowPulse { rate: 0.0, depth: 0.0, phase: 0.0 });
        let c = self.color.max(Vec3::ZERO);
        [self.position.x, self.position.y, self.position.z, self.size.max(0.0), c.x, c.y, c.z, 1.0, self.intensity.max(0.0), p.rate, p.depth.clamp(0.0, 1.0), p.phase]
    }
}

/// How a glow faces (C#: `GlowFacing`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GlowFacing {
    /// Facing the viewer: in VR, facing EACH EYE (the quad is built in each eye's view).
    #[default]
    Camera,
    /// Fixed in the scene: it spans `right` and `up` from its centre, each times half its size
    /// (longer or shorter axes stretch it); seen from both sides.
    Fixed {
        /// The direction of its width.
        right: Vec3,
        /// The direction of its height.
        up: Vec3,
    },
}

impl GlowFacing {
    /// Fixed flat across `normal`, its height `aspect` times its width (C#: `GlowFacing.Flat`).
    pub fn flat(normal: Vec3, aspect: f32) -> GlowFacing {
        let normal = normal.try_normalize().unwrap_or(Vec3::Y);
        let right = if normal.y.abs() > 0.999 { Vec3::X } else { Vec3::Y.cross(normal).normalize() };
        let up = normal.cross(right).normalize();
        GlowFacing::Fixed { right, up: up * aspect.max(0.0) }
    }
}

/// The near fade (C#: `GlowNearFade`): a glow fades as the viewer comes close, distances in
/// glow sizes: gone at `start`, whole from `end` on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowNearFade {
    /// Where the glow is gone, in sizes. Default 0.5.
    pub start: f32,
    /// Where the fade begins, in sizes. Default 2.
    pub end: f32,
}

impl Default for GlowNearFade {
    fn default() -> GlowNearFade {
        GlowNearFade { start: 0.5, end: 2.0 }
    }
}

/// How a layer's glows are blended (C#: `GlowBlend`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlowBlend {
    /// Light added to what is there (order-independent).
    #[default]
    Additive,
    /// Premultiplied colour blended over what is there (not sorted).
    Transparent,
}

/// A glow layer's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowLayerOptions {
    /// The near fade (None: off, the default).
    pub near_fade: Option<GlowNearFade>,
    /// The blending. Default additive.
    pub blend: GlowBlend,
    /// Drawn. Default true.
    pub visible: bool,
}

impl Default for GlowLayerOptions {
    fn default() -> GlowLayerOptions {
        GlowLayerOptions { near_fade: None, blend: GlowBlend::Additive, visible: true }
    }
}

/// One layer on the GPU: its two instance streams (camera-facing; oriented with their axes).
struct Layer {
    options: GlowLayerOptions,
    facing: Option<(wgpu::Buffer, u32)>,
    oriented: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    /// Its globals per eye (the eye's view and projection, the time, the near fade).
    globals: [wgpu::Buffer; 2],
    groups: [wgpu::BindGroup; 2],
    /// Multiview: both eyes' globals in one buffer (`array<Globals, 2>`) and its group.
    pair: Option<(wgpu::Buffer, wgpu::BindGroup)>,
}

const GLOBALS_BYTES: u64 = 2 * 64 + 7 * 16;

/// The glow layers and their pipelines.
pub(crate) struct GlowRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layers: Slots<GlowLayerId, Layer>,
    globals_layout: wgpu::BindGroupLayout,
    shape_group: wgpu::BindGroup,
    pipeline_layout: wgpu::PipelineLayout,
    module: Option<wgpu::ShaderModule>,
    /// The one-pass (multiview) shader, made on first use.
    module_mv: Option<wgpu::ShaderModule>,
    /// (oriented, blend, hdr, multiview) -> pipeline.
    pipelines: Vec<((bool, GlowBlend, bool, bool), wgpu::RenderPipeline)>,
    /// Multiview: write the pairs and make the one-pass pipelines (set by the scene).
    pub(crate) multiview: bool,
    color_format: wgpu::TextureFormat,
    depth_format: wgpu::TextureFormat,
    sample_count: u32,
    /// Glows drawn last frame per eye (both streams).
    pub(crate) drawn: u32,
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }
}

impl GlowRenderer {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, color_format: wgpu::TextureFormat, depth_format: wgpu::TextureFormat, sample_count: u32, white: &wgpu::TextureView) -> GlowRenderer {
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("codebrix-hmd-graphics glow"), entries: &[uniform_entry(0)] });
        let shape_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics glow shape"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics glow"), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let shape_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics glow shape"),
            layout: &shape_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(white) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics glow"), bind_group_layouts: &[Some(&globals_layout), Some(&shape_layout)], immediate_size: 0 });
        GlowRenderer { device: device.clone(), queue: queue.clone(), layers: Slots::default(), globals_layout, shape_group, pipeline_layout, module: None, module_mv: None, pipelines: Vec::new(), multiview: false, color_format, depth_format, sample_count, drawn: 0 }
    }

    pub(crate) fn create(&mut self) -> GlowLayerId {
        let globals = [0, 1].map(|_| self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics glow globals"), size: GLOBALS_BYTES, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        let groups = [0, 1].map(|i| self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics glow"), layout: &self.globals_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals[i].as_entire_binding() }] }));
        self.layers.insert(Layer { options: GlowLayerOptions::default(), facing: None, oriented: None, globals, groups, pair: None })
    }

    pub(crate) fn destroy(&mut self, id: GlowLayerId) -> bool {
        self.layers.remove(id).is_some()
    }

    pub(crate) fn set_options(&mut self, id: GlowLayerId, options: GlowLayerOptions) -> bool {
        self.layers.get_mut(id).map(|l| l.options = options).is_some()
    }

    /// Replaces a layer's list (glows of no size or intensity are left out).
    pub(crate) fn set_glows(&mut self, id: GlowLayerId, glows: &[(Glow, GlowFacing)]) -> bool {
        let Some(layer) = self.layers.get_mut(id) else {
            return false;
        };
        let (mut facing, mut oriented, mut axes) = (Vec::new(), Vec::new(), Vec::new());
        for (glow, f) in glows.iter().filter(|(g, _)| g.size > 0.0 && g.intensity > 0.0) {
            match f {
                GlowFacing::Camera => facing.extend_from_slice(&glow.record()),
                GlowFacing::Fixed { right, up } => {
                    oriented.extend_from_slice(&glow.record());
                    axes.extend_from_slice(&[right.x, right.y, right.z, up.x, up.y, up.z]);
                }
            }
        }
        let make = |data: &[f32]| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics glows"), size: (data.len() * 4) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.queue.write_buffer(&b, 0, bytemuck::cast_slice(data));
            b
        };
        layer.facing = (!facing.is_empty()).then(|| (make(&facing), (facing.len() / 12) as u32));
        layer.oriented = (!oriented.is_empty()).then(|| (make(&oriented), make(&axes), (oriented.len() / 12) as u32));
        true
    }

    /// Writes every visible layer's globals for both eyes.
    pub(crate) fn prepare(&mut self, eyes: &[EyeCamera; 2], scene_time: f64) {
        self.drawn = 0;
        let (device, layout, multiview) = (&self.device, &self.globals_layout, self.multiview);
        for (_, layer) in self.layers.iter_mut() {
            if !layer.options.visible {
                continue;
            }
            if multiview && layer.pair.is_none() {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics glow globals pair"), size: 2 * GLOBALS_BYTES, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics glow pair"), layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
                layer.pair = Some((buffer, group));
            }
            self.drawn += layer.facing.as_ref().map_or(0, |f| f.1) + layer.oriented.as_ref().map_or(0, |o| o.2);
            let fade = layer.options.near_fade.map_or(Vec2::ZERO, |f| {
                let start = f.start.max(0.0);
                Vec2::new(start, f.end.max(start + 1e-3))
            });
            for (eye, camera) in eyes.iter().enumerate() {
                let mut u = Vec::with_capacity((GLOBALS_BYTES / 4) as usize);
                u.extend_from_slice(&camera.view.to_cols_array());
                u.extend_from_slice(&camera.projection.to_cols_array());
                // Time (wrapped at an hour), no shader sRGB encoding, round shape, glows.
                u.extend_from_slice(&[(scene_time % 3600.0) as f32, 0.0, 0.0, 0.0]);
                u.extend_from_slice(&Vec4::new(fade.x, fade.y, 0.0, 0.0).to_array());
                u.extend_from_slice(&[0.0; 20]);
                self.queue.write_buffer(&layer.globals[eye], 0, bytemuck::cast_slice(&u));
                if let (true, Some((pair, _))) = (multiview, &layer.pair) {
                    self.queue.write_buffer(pair, eye as u64 * GLOBALS_BYTES, bytemuck::cast_slice(&u));
                }
            }
        }
    }

    fn pipeline(&mut self, oriented: bool, blend: GlowBlend, hdr: bool, multiview: bool) -> usize {
        if let Some(i) = self.pipelines.iter().position(|p| p.0 == (oriented, blend, hdr, multiview)) {
            return i;
        }
        let device = &self.device;
        let module = if multiview {
            self.module_mv.get_or_insert_with(|| {
                let source = crate::render::multiview::multiview_source(include_str!("glow.wgsl"), "globals", crate::render::multiview::GLOW_PER_EYE);
                device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics glow multiview"), source: wgpu::ShaderSource::Wgsl(source.into()) })
            })
        } else {
            self.module.get_or_insert_with(|| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics glow"), source: wgpu::ShaderSource::Wgsl(include_str!("glow.wgsl").into()) }))
        };
        let instance = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let axes = wgpu::vertex_attr_array![3 => Float32x3, 4 => Float32x3];
        let mut buffers = vec![wgpu::VertexBufferLayout { array_stride: 48, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance }];
        if oriented {
            buffers.push(wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Instance, attributes: &axes });
        }
        let blend_state = match blend {
            GlowBlend::Additive => wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } },
            GlowBlend::Transparent => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics glow"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState { module, entry_point: Some(if oriented { "vs_oriented" } else { "vs_main" }), compilation_options: Default::default(), buffers: &buffers },
            fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: if hdr { HDR_FORMAT } else { self.color_format }, blend: Some(blend_state), write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: self.depth_format, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: self.sample_count, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: if multiview { crate::render::multiview::both_views() } else { None },
            cache: None,
        });
        self.pipelines.push(((oriented, blend, hdr, multiview), pipeline));
        self.pipelines.len() - 1
    }

    /// Makes the pipelines this frame's layers need (before the eye passes).
    pub(crate) fn ensure_pipelines(&mut self, hdr: bool) {
        let wanted: Vec<(bool, GlowBlend)> = self.layers.iter().filter(|(_, l)| l.options.visible).flat_map(|(_, l)| [(false, l.options.blend, l.facing.is_some()), (true, l.options.blend, l.oriented.is_some())]).filter(|w| w.2).map(|w| (w.0, w.1)).collect();
        for (oriented, blend) in wanted {
            self.pipeline(oriented, blend, hdr, false);
            if self.multiview {
                self.pipeline(oriented, blend, hdr, true);
            }
        }
    }

    /// Draws every visible layer into eye `eye`'s pass (after the blended parts).
    /// With `eye` [`crate::render::models::BOTH_EYES`], both eyes in one pass (multiview).
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize, hdr: bool) {
        let mv = eye == crate::render::models::BOTH_EYES;
        let find = |key: (bool, GlowBlend, bool)| self.pipelines.iter().find(|p| p.0 == (key.0, key.1, key.2, mv)).map(|p| &p.1);
        for (_, layer) in self.layers.iter() {
            if !layer.options.visible {
                continue;
            }
            match (&layer.pair, mv) {
                (Some((_, group)), true) => pass.set_bind_group(0, group, &[]),
                (None, true) => continue,
                _ => pass.set_bind_group(0, &layer.groups[eye.min(1)], &[]),
            }
            pass.set_bind_group(1, &self.shape_group, &[]);
            if let (Some((buffer, count)), Some(p)) = (&layer.facing, find((false, layer.options.blend, hdr))) {
                pass.set_pipeline(p);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..6, 0..*count);
            }
            if let (Some((buffer, axes, count)), Some(p)) = (&layer.oriented, find((true, layer.options.blend, hdr))) {
                pass.set_pipeline(p);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.set_vertex_buffer(1, axes.slice(..));
                pass.draw(0..6, 0..*count);
            }
        }
    }
}
