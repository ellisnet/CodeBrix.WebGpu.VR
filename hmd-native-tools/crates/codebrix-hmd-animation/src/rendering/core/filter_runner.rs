//! Crate-internal: the GPU half of SVG FILTER EFFECTS - a [`FilterJob`] (one filtered group's
//! primitives lowered to passes by svg/svg_filter.rs) run into the frame's encoder before the
//! drawing that shows its result. Each step is one full-raster triangle drawn into a value
//! texture (`Rgba16Float`, PREMULTIPLIED LINEAR colour) inside its primitive subregion (a scissor;
//! outside it the value is transparent black, as the specification says), reading at most two
//! inputs: earlier values, the source picture (the group drawn at the raster: premultiplied
//! sRGB-encoded bytes), its alpha, or an feImage picture. A step whose primitive works in sRGB
//! (`color-interpolation-filters: sRGB`) converts its inputs into that space and its result back.
//! The last step's value is stored into the job's output picture (premultiplied sRGB-encoded
//! bytes, the crate's picture convention), which the drawing then shows as a picture.
//!
//! Value textures are kept from frame to frame by raster size, and a value's texture is used
//! again once no later step reads it.

use std::collections::HashMap;

use codebrix_hmd_gpu::{wgpu, GpuContext};

use crate::rendering::picture_target::{PictureTarget, PICTURE_FORMAT};

/// The format of the filter's value textures: premultiplied linear colour in half floats.
const VALUE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The size of one step's parameters in the uniform buffer (a dynamic offset's alignment).
const STEP_STRIDE: u64 = 256;

/// What a step computes (the shader's `op`, filter.wgsl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum FilterOp {
    /// The input as it is (clipped to the subregion).
    Copy = 0,
    /// The input moved by p0.xy pixels (rounded to whole pixels).
    Offset = 1,
    /// The colour p0 (premultiplied, working space).
    Flood = 2,
    /// One horizontal pass of a Gaussian (sigma p0.x, radius q0.x, step q0.y).
    BlurX = 3,
    /// One vertical pass of a Gaussian.
    BlurY = 4,
    /// feComposite (operator q0.x; arithmetic k1..k4 in p0): in0 over / in / ... in1.
    Composite = 5,
    /// feBlend (mode q0.x): in0 over the backdrop in1.
    Blend = 6,
    /// feColorMatrix (the 4 x 5 matrix in p0..p4, row by row).
    ColorMatrix = 7,
    /// feComponentTransfer (types q0, parameters p0..p3, tables in the data).
    ComponentTransfer = 8,
    /// feMorphology along x (radius q0.x, dilate q0.y), clipped to the subregion.
    MorphologyX = 9,
    /// feMorphology along y.
    MorphologyY = 10,
    /// feConvolveMatrix (order, target in q0; edge mode, preserve alpha, kernel offset in q1;
    /// divisor and bias in p0).
    Convolve = 11,
    /// feDisplacementMap (scale p0.xy, channels q0.xy; in1 the map).
    Displacement = 12,
    /// feTile (the tile p0, pixels).
    Tile = 13,
    /// feTurbulence (octaves, fractal, stitch, lattice offset in q0; frequencies p0, the stitch
    /// tile p1, pixels to user units p2 p3).
    Turbulence = 14,
    /// feDiffuseLighting / feSpecularLighting.
    Lighting = 15,
    /// feDropShadow's last step: in1 over the shadow of in0 (blurred) moved by p0.xy, coloured p1.
    DropShadow = 16,
    /// The final store: in0 into the output picture as premultiplied sRGB-encoded bytes.
    Store = 17,
}

/// Where a step's input comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterInput {
    /// Nothing (transparent black).
    None,
    /// The source picture.
    Source,
    /// The source picture's alpha (colour black).
    SourceAlpha,
    /// An feImage picture (an index into the job's images).
    Image(u32),
    /// An earlier step's value.
    Value(u32),
}

/// One pass.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FilterStep {
    pub(crate) op: FilterOp,
    pub(crate) inputs: [FilterInput; 2],
    /// The value it makes.
    pub(crate) out: u32,
    /// The subregion, whole pixels (x0, y0, x1, y1).
    pub(crate) rect: [i32; 4],
    /// The primitive works in sRGB (its inputs converted into it, its result back).
    pub(crate) srgb: bool,
    pub(crate) p: [[f32; 4]; 8],
    pub(crate) q: [[u32; 4]; 2],
}

impl FilterStep {
    pub(crate) fn new(op: FilterOp, inputs: [FilterInput; 2], rect: [i32; 4], srgb: bool) -> FilterStep {
        FilterStep { op, inputs, out: 0, rect, srgb, p: [[0.0; 4]; 8], q: [[0; 4]; 2] }
    }
}

/// One filtered group's filter at its raster (crate-internal; made by svg/svg_filter.rs `lower`).
#[derive(Clone, Debug)]
pub(crate) struct FilterJob {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The group's content drawn at the raster.
    pub(crate) source: PictureTarget,
    /// feImage pictures (drawn at the raster).
    pub(crate) images: Vec<PictureTarget>,
    /// Receives the result.
    pub(crate) output: PictureTarget,
    pub(crate) steps: Vec<FilterStep>,
    /// The result (the last primitive's value).
    pub(crate) result: FilterInput,
    /// Tables, kernels and turbulence lattices the steps index.
    pub(crate) data: Vec<f32>,
    /// How many values the steps make.
    pub(crate) values: u32,
}

impl FilterJob {
    /// Appends a step making a new value; returns that value.
    pub(crate) fn push(&mut self, mut step: FilterStep) -> FilterInput {
        step.out = self.values;
        self.values += 1;
        self.steps.push(step);
        FilterInput::Value(self.values - 1)
    }

    /// A Gaussian blur of `input` with standard deviations `sigma` (pixels along x and y), the
    /// passes over the whole raster and the result clipped to `rect`. A sigma of 0 leaves that
    /// axis alone; both 0: the input itself. Each pass reads 3 sigma either side; for wide blurs
    /// (more than 64 texels either side) the texels are read with a step and weighted by the
    /// Gaussian at their distance.
    pub(crate) fn blur(&mut self, input: FilterInput, sigma: (f32, f32), rect: [i32; 4], srgb: bool) -> FilterInput {
        let full = [0, 0, self.width as i32, self.height as i32];
        let mut value = input;
        if !(sigma.0 > 0.0) && !(sigma.1 > 0.0) {
            return input;
        }
        for (axis, s) in [(FilterOp::BlurX, sigma.0), (FilterOp::BlurY, sigma.1)] {
            if !(s > 0.0) {
                continue;
            }
            let radius = (3.0 * s).ceil().max(1.0) as u32;
            let stride = radius.div_ceil(64).max(1);
            let last = axis == FilterOp::BlurY || !(sigma.1 > 0.0);
            let mut step = FilterStep::new(axis, [value, FilterInput::None], if last { rect } else { full }, srgb);
            step.p[0][0] = s;
            step.q[0] = [radius, stride, 0, 0];
            value = self.push(step);
        }
        value
    }
}

/// The GPU state of the filter passes: three pipelines (values, the final store, the same shader)
/// and the value textures kept by raster size.
pub(crate) struct FilterRunner {
    layout0: wgpu::BindGroupLayout,
    layout1: wgpu::BindGroupLayout,
    to_value: wgpu::RenderPipeline,
    to_picture: wgpu::RenderPipeline,
    /// A 1 x 1 transparent texture for an input that is not there.
    blank: wgpu::TextureView,
    /// The value textures by raster size (in the order they were made).
    pools: HashMap<(u32, u32), Vec<(wgpu::Texture, wgpu::TextureView)>>,
}

impl FilterRunner {
    pub(crate) fn new(device: &wgpu::Device) -> FilterRunner {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("animation svg filter"), source: wgpu::ShaderSource::Wgsl(include_str!("filter.wgsl").into()) });
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("animation svg filter step"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(STEP_STRIDE) }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }, count: None },
            ],
        });
        let texture = |binding| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None };
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("animation svg filter inputs"), entries: &[texture(0), texture(1)] });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("animation svg filter"), bind_group_layouts: &[Some(&layout0), Some(&layout1)], immediate_size: 0 });
        let make = |format: wgpu::TextureFormat, label: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_filter"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_filter"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let to_value = make(VALUE_FORMAT, "animation svg filter value");
        let to_picture = make(PICTURE_FORMAT, "animation svg filter result");
        let blank = device.create_texture(&wgpu::TextureDescriptor { label: Some("animation svg filter none"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: VALUE_FORMAT, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
        let blank = blank.create_view(&wgpu::TextureViewDescriptor::default());
        FilterRunner { layout0, layout1, to_value, to_picture, blank, pools: HashMap::new() }
    }

    /// Records the job's passes into `encoder` (the job's pictures must already be drawn in it).
    pub(crate) fn run(&mut self, context: &GpuContext, encoder: &mut wgpu::CommandEncoder, job: &FilterJob) {
        let device = context.device();
        let queue = context.queue();
        let (w, h) = (job.width, job.height);
        if w == 0 || h == 0 {
            return;
        }
        // Which value texture each value lives in: a texture is used again after the last step
        // that reads the value it held.
        let mut last_read = vec![0usize; job.values as usize];
        for (i, s) in job.steps.iter().enumerate() {
            for input in s.inputs {
                if let FilterInput::Value(v) = input {
                    last_read[v as usize] = i;
                }
            }
        }
        if let FilterInput::Value(v) = job.result {
            last_read[v as usize] = usize::MAX;
        }
        let mut slot_of = vec![usize::MAX; job.values as usize];
        let mut free: Vec<usize> = Vec::new();
        let mut slots = 0usize;
        let mut releases: Vec<Vec<usize>> = vec![Vec::new(); job.steps.len()];
        for (i, s) in job.steps.iter().enumerate() {
            let slot = free.pop().unwrap_or_else(|| {
                slots += 1;
                slots - 1
            });
            slot_of[s.out as usize] = slot;
            if last_read[s.out as usize] != usize::MAX {
                let at = last_read[s.out as usize].max(i);
                releases[at].push(slot);
            }
            // A slot read by this step for the last time is free for the NEXT step.
            for r in std::mem::take(&mut releases[i]) {
                free.push(r);
            }
        }
        let pool = self.pools.entry((w, h)).or_default();
        while pool.len() < slots {
            let texture = device.create_texture(&wgpu::TextureDescriptor { label: Some("animation svg filter value"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: VALUE_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            pool.push((texture, view));
        }
        // Only the pools of this size stay (a filter shown at another size lets its old ones go).
        self.pools.retain(|k, _| *k == (w, h));
        let pool = &self.pools[&(w, h)];
        let source = job.source.texture(device).view;
        let images: Vec<wgpu::TextureView> = job.images.iter().map(|p| p.texture(device).view).collect();
        let output = job.output.texture(device).view;

        // The steps' parameters (and the store), one 256-byte block each.
        let mut steps: Vec<&FilterStep> = job.steps.iter().collect();
        let store = FilterStep::new(FilterOp::Store, [job.result, FilterInput::None], [0, 0, w as i32, h as i32], false);
        steps.push(&store);
        let mut uniform = vec![0u8; steps.len() * STEP_STRIDE as usize];
        for (k, s) in steps.iter().enumerate() {
            let block = &mut uniform[k * STEP_STRIDE as usize..(k + 1) * STEP_STRIDE as usize];
            let kind = |i: FilterInput| -> u32 {
                match i {
                    FilterInput::None => 0,
                    FilterInput::Value(_) => 1,
                    FilterInput::Source | FilterInput::Image(_) => 2,
                    FilterInput::SourceAlpha => 3,
                }
            };
            let words: [u32; 8] = [s.op as u32, kind(s.inputs[0]), kind(s.inputs[1]), s.srgb as u32, 0, 0, 0, 0];
            for (i, v) in words.iter().enumerate() {
                block[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
            let rect = [s.rect[0] as f32, s.rect[1] as f32, s.rect[2] as f32, s.rect[3] as f32, w as f32, h as f32, 0.0, 0.0];
            for (i, v) in rect.iter().enumerate() {
                block[32 + i * 4..36 + i * 4].copy_from_slice(&v.to_le_bytes());
            }
            for (j, row) in s.p.iter().enumerate() {
                for (i, v) in row.iter().enumerate() {
                    let o = 64 + j * 16 + i * 4;
                    block[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            for (j, row) in s.q.iter().enumerate() {
                for (i, v) in row.iter().enumerate() {
                    let o = 192 + j * 16 + i * 4;
                    block[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("animation svg filter steps"), size: uniform.len() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&uniform_buffer, 0, &uniform);
        let mut data: Vec<u8> = job.data.iter().flat_map(|v| v.to_le_bytes()).collect();
        if data.is_empty() {
            data.extend_from_slice(&[0; 4]);
        }
        let data_buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("animation svg filter data"), size: data.len() as u64, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&data_buffer, 0, &data);
        let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("animation svg filter step"),
            layout: &self.layout0,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &uniform_buffer, offset: 0, size: wgpu::BufferSize::new(STEP_STRIDE) }) },
                wgpu::BindGroupEntry { binding: 1, resource: data_buffer.as_entire_binding() },
            ],
        });
        let view_of = |i: FilterInput| -> &wgpu::TextureView {
            match i {
                FilterInput::None => &self.blank,
                FilterInput::Source | FilterInput::SourceAlpha => &source,
                FilterInput::Image(k) => images.get(k as usize).unwrap_or(&self.blank),
                FilterInput::Value(v) => &pool[slot_of[v as usize]].1,
            }
        };
        for (k, s) in steps.iter().enumerate() {
            let group1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("animation svg filter inputs"),
                layout: &self.layout1,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view_of(s.inputs[0])) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view_of(s.inputs[1])) }],
            });
            let (target, pipeline) = if s.op == FilterOp::Store { (&output, &self.to_picture) } else { (&pool[slot_of[s.out as usize]].1, &self.to_value) };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("animation svg filter pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let x0 = s.rect[0].clamp(0, w as i32) as u32;
            let y0 = s.rect[1].clamp(0, h as i32) as u32;
            let x1 = s.rect[2].clamp(0, w as i32) as u32;
            let y1 = s.rect[3].clamp(0, h as i32) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group0, &[(k as u64 * STEP_STRIDE) as u32]);
            pass.set_bind_group(1, &group1, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
