//! Sprite canvases: textures a [`SpriteList`] is drawn into on the GPU (the WebPlatform sprite
//! batch's shader and vertex, unchanged), drawn again ONLY when the list changes or an animated
//! texture in it shows a new frame - never per eye. The canvas is an ordinary scene texture
//! ([`crate::Scene::sprite_canvas_texture`]): show it on a panel or put it on a material.
//!
//! THE PICTURE: `Rgba8UnormSrgb` (or `Rgba8Unorm`), cleared to the canvas's colour, optionally
//! drawn with 4x multisampling (smooth shape edges) and resolved; no mip chain (a canvas is a
//! panel's picture, shown at about its own size). Where the clear colour is transparent, what is
//! drawn with straight alpha leaves PREMULTIPLIED colour (colour times coverage) - the browser
//! canvas convention: show such a canvas with premultiplied-alpha blending.

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec4};

use codebrix_hmd_gpu::text::{ParagraphOptions, TextImageOptions, layout_paragraph, render_paragraph};

use crate::color4::Color4;
use crate::error::GraphicsError;
use crate::ids::{Slots, SpriteCanvasId, TextureId};
use crate::render::gpu::{GpuTexture, upload_levels};
use crate::sprites::sprite_list::{BlendPreset, QuadSource, SpriteList, uvs};

/// The settings fixed when a sprite canvas is made.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteCanvasOptions {
    /// Width in pixels (1 to 8192).
    pub width: u32,
    /// Height in pixels (1 to 8192).
    pub height: u32,
    /// The colour the canvas is cleared to before each drawing (linear). Default transparent.
    pub clear: Color4,
    /// True for an sRGB texture (colour pictures; the default), false for linear data.
    pub srgb: bool,
    /// True to draw with 4x multisampling (smooth edges on shapes; default true).
    pub multisample: bool,
    /// A label for debugging tools.
    pub label: Option<String>,
}

impl Default for SpriteCanvasOptions {
    fn default() -> SpriteCanvasOptions {
        SpriteCanvasOptions { width: 512, height: 512, clear: Color4::TRANSPARENT, srgb: true, multisample: true, label: None }
    }
}

/// One vertex of the sprite shader (24 bytes): position in canvas pixels (y down), texture
/// coordinate, colour packed RGBA (red lowest byte), and 1 to multiply by the texture or 0 for a
/// flat colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpriteVertex {
    pub(crate) position: [f32; 2],
    pub(crate) tex_coord: [f32; 2],
    pub(crate) color: u32,
    pub(crate) textured: f32,
}

// SAFETY: #[repr(C)], six 4-byte fields and no padding: every bit pattern is a valid value.
unsafe impl bytemuck::Zeroable for SpriteVertex {}
// SAFETY: as above; the type is Copy and 'static.
unsafe impl bytemuck::Pod for SpriteVertex {}

/// A run of quads that share one texture: one indexed draw.
struct Run {
    group: wgpu::BindGroup,
    first_quad: u32,
    quad_count: u32,
}

/// A picture of text a canvas keeps (font id, text, size bits) -> texture and its origin.
type TextPicture = ((u64, String, u32), Arc<GpuTexture>, Vec2, Vec2);

/// One canvas.
struct Canvas {
    texture: TextureId,
    gpu: Arc<GpuTexture>,
    msaa: Option<wgpu::TextureView>,
    width: u32,
    height: u32,
    clear: Color4,
    format: wgpu::TextureFormat,
    samples: u32,
    globals_group: wgpu::BindGroup,
    vertices: Option<wgpu::Buffer>,
    runs: Vec<Run>,
    blend: BlendPreset,
    /// The animated textures the list draws (a new frame of one draws the canvas again).
    animated: Vec<TextureId>,
    texts: Vec<TextPicture>,
    /// The list changed (or the clear colour): draw it in the next frame work.
    dirty: bool,
}

/// Every canvas of a scene and the sprite pipelines (made when the first canvas is made).
pub(crate) struct SpriteCanvases {
    device: wgpu::Device,
    queue: wgpu::Queue,
    canvases: Slots<SpriteCanvasId, Canvas>,
    module: wgpu::ShaderModule,
    globals_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    linear: wgpu::Sampler,
    nearest: wgpu::Sampler,
    white: Arc<GpuTexture>,
    /// (format, samples, blend) -> pipeline.
    pipelines: Vec<((wgpu::TextureFormat, u32, BlendPreset), wgpu::RenderPipeline)>,
    indices: Option<(wgpu::Buffer, u32)>,
    /// Canvases drawn in the last frame work.
    pub(crate) drawn: u32,
}

impl SpriteCanvases {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue, white: Arc<GpuTexture>) -> SpriteCanvases {
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics sprite globals"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(64) }, count: None }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-graphics sprite texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-graphics sprites"), bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)], immediate_size: 0 });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-graphics sprites"), source: wgpu::ShaderSource::Wgsl(include_str!("sprite.wgsl").into()) });
        let sampler = |filter: wgpu::FilterMode| device.create_sampler(&wgpu::SamplerDescriptor { label: Some("codebrix-hmd-graphics sprites"), mag_filter: filter, min_filter: filter, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() });
        SpriteCanvases { device: device.clone(), queue: queue.clone(), canvases: Slots::default(), module, globals_layout, texture_layout, pipeline_layout, linear: sampler(wgpu::FilterMode::Linear), nearest: sampler(wgpu::FilterMode::Nearest), white, pipelines: Vec::new(), indices: None, drawn: 0 }
    }

    /// A canvas; returns its id and its texture (the caller enters it in the scene's textures and
    /// passes the id back with [`SpriteCanvases::adopt`]).
    pub(crate) fn make_texture(&self, options: &SpriteCanvasOptions) -> Result<(GpuTexture, Option<wgpu::TextureView>), GraphicsError> {
        let (w, h) = (options.width, options.height);
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return Err(GraphicsError::new(format!("A sprite canvas is 1 to 8192 pixels on each side; {w} x {h} was asked for.")));
        }
        let format = if options.srgb { wgpu::TextureFormat::Rgba8UnormSrgb } else { wgpu::TextureFormat::Rgba8Unorm };
        let label = options.label.clone().unwrap_or_else(|| "codebrix-hmd-graphics sprite canvas".to_string());
        let make = |samples: u32, usage: wgpu::TextureUsages| self.device.create_texture(&wgpu::TextureDescriptor { label: Some(&label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
        let texture = make(1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST);
        let msaa = options.multisample.then(|| make(4, wgpu::TextureUsages::RENDER_ATTACHMENT).create_view(&Default::default()));
        Ok((GpuTexture { view: texture.create_view(&Default::default()), texture, bytes: u64::from(w) * u64::from(h) * 4 }, msaa))
    }

    pub(crate) fn adopt(&mut self, texture: TextureId, gpu: Arc<GpuTexture>, msaa: Option<wgpu::TextureView>, options: &SpriteCanvasOptions) -> SpriteCanvasId {
        let (w, h) = (options.width as f32, options.height as f32);
        // Canvas pixels (origin top-left, y down) to clip space.
        let projection = Mat4::from_cols(Vec4::new(2.0 / w, 0.0, 0.0, 0.0), Vec4::new(0.0, -2.0 / h, 0.0, 0.0), Vec4::new(0.0, 0.0, 1.0, 0.0), Vec4::new(-1.0, 1.0, 0.0, 1.0));
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics sprite globals"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&projection.to_cols_array()));
        let globals_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-graphics sprite globals"), layout: &self.globals_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }] });
        let format = gpu.texture.format();
        let samples = if msaa.is_some() { 4 } else { 1 };
        // A new canvas shows its clear colour from the first frame.
        self.canvases.insert(Canvas { texture, gpu, msaa, width: options.width, height: options.height, clear: options.clear, format, samples, globals_group, vertices: None, runs: Vec::new(), blend: BlendPreset::AlphaBlend, animated: Vec::new(), texts: Vec::new(), dirty: true })
    }

    pub(crate) fn texture(&self, id: SpriteCanvasId) -> Option<TextureId> {
        self.canvases.get(id).map(|c| c.texture)
    }

    pub(crate) fn destroy(&mut self, id: SpriteCanvasId) -> Option<TextureId> {
        self.canvases.remove(id).map(|c| c.texture)
    }

    pub(crate) fn set_clear(&mut self, id: SpriteCanvasId, clear: Color4) -> bool {
        self.canvases
            .get_mut(id)
            .map(|c| {
                c.clear = clear;
                c.dirty = true;
            })
            .is_some()
    }

    fn texture_group(&self, view: &wgpu::TextureView, nearest: bool) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-graphics sprite texture"),
            layout: &self.texture_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(if nearest { &self.nearest } else { &self.linear }) }],
        })
    }

    /// Replaces a canvas's list: texts are laid out and drawn into pictures (kept between lists
    /// when the same text comes again), every quad becomes four vertices, quads become runs of
    /// one texture (shapes never break a run - C#'s rule), and the canvas is drawn in the next
    /// frame work. `lookup` gives a scene texture's GPU texture, size and whether it is animated.
    pub(crate) fn set(&mut self, id: SpriteCanvasId, list: &SpriteList, lookup: impl Fn(TextureId) -> Option<(Arc<GpuTexture>, Vec2, bool)>) -> Result<(), GraphicsError> {
        let Some(canvas) = self.canvases.get(id) else {
            return Err(GraphicsError::new("No such sprite canvas."));
        };
        let old_texts = canvas.texts.clone();
        // The pictures of the list's texts.
        let mut texts: Vec<TextPicture> = Vec::with_capacity(list.texts.len());
        for t in &list.texts {
            let key = (t.font.id(), t.text.clone(), t.size.to_bits());
            let found = old_texts.iter().chain(texts.iter()).find(|k| k.0 == key).cloned();
            if let Some(kept) = found {
                texts.push(kept);
                continue;
            }
            let paragraph = layout_paragraph(&t.font, &t.text, t.size, &ParagraphOptions::default());
            let image = render_paragraph(&t.font, &paragraph, &TextImageOptions { padding: 1, ..TextImageOptions::default() });
            let level = crate::data::MipLevel { width: image.width, height: image.height, pixels: image.pixels };
            let gpu = Arc::new(upload_levels(&self.device, &self.queue, "codebrix-hmd-graphics sprite text", &[level], true));
            texts.push((key, gpu, Vec2::new(image.width as f32, image.height as f32), Vec2::new(image.origin.0, image.origin.1)));
        }
        let mut vertices: Vec<SpriteVertex> = Vec::with_capacity(list.quads.len() * 4);
        // (texture pointer, its view) per run.
        let mut runs: Vec<(Option<Arc<GpuTexture>>, u32, u32)> = Vec::new();
        let mut animated = Vec::new();
        for (index, quad) in list.quads.iter().enumerate() {
            let (texture, corners, uv0, uv1) = match &quad.source {
                QuadSource::Shape => (None, quad.corners, Vec2::ZERO, Vec2::ZERO),
                QuadSource::Texture(id, source) => {
                    let (gpu, size, is_animated) = lookup(*id).ok_or_else(|| GraphicsError::new(format!("Quad {index} of the sprite list names a texture that does not exist (it was destroyed, or the id is not a texture's).")))?;
                    if is_animated && !animated.contains(id) {
                        animated.push(*id);
                    }
                    let (uv0, uv1) = uvs(*source, size);
                    (Some(gpu), quad.corners, uv0, uv1)
                }
                QuadSource::Text(n) => {
                    let (t, (_, gpu, size, origin)) = (&list.texts[*n], &texts[*n]);
                    let top_left = t.origin - *origin;
                    let corners = [top_left, top_left + Vec2::new(size.x, 0.0), top_left + *size, top_left + Vec2::new(0.0, size.y)].map(|c| t.transform.transform_point2(c));
                    (Some(gpu.clone()), corners, Vec2::ZERO, Vec2::ONE)
                }
            };
            let textured = texture.is_some();
            let quad_index = (vertices.len() / 4) as u32;
            match (texture, runs.last_mut()) {
                // A shape joins the run before it, whatever its texture.
                (None, Some(last)) => last.2 += 1,
                (None, None) => runs.push((None, quad_index, 1)),
                (Some(t), Some(last)) if last.0.as_ref().is_some_and(|l| Arc::ptr_eq(l, &t)) => last.2 += 1,
                (Some(t), _) => runs.push((Some(t), quad_index, 1)),
            }
            let uv = [uv0, Vec2::new(uv1.x, uv0.y), uv1, Vec2::new(uv0.x, uv1.y)];
            for (corner, uv) in corners.iter().zip(uv) {
                vertices.push(SpriteVertex { position: [corner.x, corner.y], tex_coord: [uv.x, uv.y], color: quad.color, textured: if textured { 1.0 } else { 0.0 } });
            }
        }
        let quads = (vertices.len() / 4) as u32;
        self.ensure_indices(quads);
        let vertex_buffer = (!vertices.is_empty()).then(|| {
            let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics sprite vertices"), size: (vertices.len() * 24) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.queue.write_buffer(&b, 0, bytemuck::cast_slice(&vertices));
            b
        });
        let runs: Vec<Run> = runs.into_iter().map(|(t, first_quad, quad_count)| Run { group: self.texture_group(&t.as_ref().unwrap_or(&self.white).view, list.nearest), first_quad, quad_count }).collect();
        let (format, samples) = {
            let c = self.canvases.get(id).expect("checked above");
            (c.format, c.samples)
        };
        self.pipeline(format, samples, list.blend);
        let canvas = self.canvases.get_mut(id).expect("checked above");
        canvas.vertices = vertex_buffer;
        canvas.runs = runs;
        canvas.blend = list.blend;
        canvas.animated = animated;
        canvas.texts = texts;
        canvas.dirty = true;
        Ok(())
    }

    fn ensure_indices(&mut self, quads: u32) {
        if self.indices.as_ref().is_some_and(|(_, n)| *n >= quads) || quads == 0 {
            return;
        }
        let count = quads.next_power_of_two().max(64);
        let mut indices = Vec::with_capacity(count as usize * 6);
        for quad in 0..count {
            let v = quad * 4;
            indices.extend_from_slice(&[v, v + 1, v + 2, v, v + 2, v + 3]);
        }
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-graphics sprite indices"), size: (indices.len() * 4) as u64, usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&buffer, 0, bytemuck::cast_slice(&indices));
        self.indices = Some((buffer, count));
    }

    fn pipeline(&mut self, format: wgpu::TextureFormat, samples: u32, blend: BlendPreset) -> usize {
        if let Some(i) = self.pipelines.iter().position(|p| p.0 == (format, samples, blend)) {
            return i;
        }
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4, 3 => Float32];
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-graphics sprites"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState { module: &self.module, entry_point: Some("vs_main"), compilation_options: Default::default(), buffers: &[wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes }] },
            fragment: Some(wgpu::FragmentState { module: &self.module, entry_point: Some("fs_main"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: blend.to_wgpu(), write_mask: wgpu::ColorWrites::ALL })] }),
            // Sprites are seen from the front only, but a mirrored transform turns their winding:
            // nothing is culled (as the browser batch).
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.push(((format, samples, blend), pipeline));
        self.pipelines.len() - 1
    }

    /// True when a canvas must be drawn this frame: its list changed, or an animated texture it
    /// draws is in `changed`.
    pub(crate) fn has_work(&self, changed: &[TextureId]) -> bool {
        self.canvases.iter().any(|(_, c)| c.dirty || c.animated.iter().any(|a| changed.contains(a)))
    }

    /// Draws every canvas that needs it into its texture (one render pass each), with
    /// `timestamps` at the first pass's beginning.
    pub(crate) fn record(&mut self, encoder: &mut wgpu::CommandEncoder, changed: &[TextureId], mut timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>) {
        self.drawn = 0;
        for (_, canvas) in self.canvases.iter_mut() {
            if !(canvas.dirty || canvas.animated.iter().any(|a| changed.contains(a))) {
                continue;
            }
            canvas.dirty = false;
            self.drawn += 1;
            let (view, resolve) = match &canvas.msaa {
                Some(m) => (m, Some(&canvas.gpu.view)),
                None => (&canvas.gpu.view, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("codebrix-hmd-graphics sprite canvas"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: resolve, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(canvas.clear.to_wgpu()), store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } } })],
                depth_stencil_attachment: None,
                timestamp_writes: timestamps.take(),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (Some(vertices), Some((indices, _))) = (&canvas.vertices, &self.indices) else {
                continue;
            };
            let Some(p) = self.pipelines.iter().find(|p| p.0 == (canvas.format, canvas.samples, canvas.blend)) else {
                continue;
            };
            pass.set_pipeline(&p.1);
            pass.set_bind_group(0, &canvas.globals_group, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for run in &canvas.runs {
                pass.set_bind_group(1, &run.group, &[]);
                pass.draw_indexed(run.first_quad * 6..(run.first_quad + run.quad_count) * 6, 0, 0..1);
            }
        }
    }

    /// A canvas's size in pixels.
    pub(crate) fn size(&self, id: SpriteCanvasId) -> Option<(u32, u32)> {
        self.canvases.get(id).map(|c| (c.width, c.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vertex_is_the_sprite_shaders_24_bytes() {
        assert_eq!(std::mem::size_of::<SpriteVertex>(), 24);
        assert_eq!((std::mem::offset_of!(SpriteVertex, color), std::mem::offset_of!(SpriteVertex, textured)), (16, 20));
        let module = naga::front::wgsl::parse_str(include_str!("sprite.wgsl")).expect("parses");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).expect("validates");
    }

    #[test]
    fn the_defaults_are_a_transparent_multisampled_srgb_canvas() {
        let o = SpriteCanvasOptions::default();
        assert_eq!((o.width, o.height, o.clear, o.srgb, o.multisample), (512, 512, Color4::TRANSPARENT, true, true));
    }
}
