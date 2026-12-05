//! COVERAGE TEXT, THE GPU HALF (Not in C#): the glyph pipeline (common.wgsl + glyphs.wgsl: an
//! instanced quad per glyph into the renderer's 4x targets, inside the clip depth, blended
//! premultiplied "over" as every draw is), one R8 texture per page of the glyph atlas, and the
//! frame's instance buffer. MADE ON FIRST USE: a renderer that never draws coverage text makes
//! none of it. A page's texture belongs to its SLOT: it is made when the page is new or has grown;
//! otherwise only the page's changed region is written - all of it after the page was emptied for
//! reuse (a new serial, the same slot and texture), nothing for a still scene. A page that is gone
//! loses its texture.

use std::collections::HashMap;

use codebrix_hmd_gpu::wgpu;

use crate::rendering::core::build::GlyphInstance;
use crate::rendering::core::glyph_pages::GlyphPages;

/// A page's texture and its bind group (group 1 of the glyph pipeline).
struct PageTexture {
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
}

/// The glyph pipeline, the pages' textures and the instance buffer of one renderer.
pub(crate) struct GlyphGpu {
    pub(crate) pipeline: wgpu::RenderPipeline,
    layout_page: wgpu::BindGroupLayout,
    pages: HashMap<u64, PageTexture>,
    pub(crate) instances: Option<wgpu::Buffer>,
}

impl GlyphGpu {
    /// The pipeline for the renderer's targets (`color`, 4 samples, `stencil` compared with the
    /// clip depth as every composite is), over the frame bind group's layout.
    pub(crate) fn new(device: &wgpu::Device, layout0: &wgpu::BindGroupLayout, color: wgpu::TextureFormat, depth_stencil: Option<wgpu::DepthStencilState>, samples: u32) -> GlyphGpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("animation coverage text"), source: wgpu::ShaderSource::Wgsl(concat!(include_str!("common.wgsl"), include_str!("glyphs.wgsl")).into()) });
        let layout_page = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("animation glyph page"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("animation coverage text"), bind_group_layouts: &[Some(layout0), Some(&layout_page)], immediate_size: 0 });
        let attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 3 },
        ];
        let buffers = [wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<GlyphInstance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes }];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("animation coverage text"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_glyph"), compilation_options: wgpu::PipelineCompilationOptions::default(), buffers: &buffers },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..wgpu::PrimitiveState::default() },
            depth_stencil,
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs_glyph"), compilation_options: wgpu::PipelineCompilationOptions::default(), targets: &[Some(wgpu::ColorTargetState { format: color, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        GlyphGpu { pipeline, layout_page, pages: HashMap::new(), instances: None }
    }

    /// Brings the pages' textures in step with the atlas (see the module's text) and writes the
    /// frame's instances; returns the texel bytes written.
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, pages: &mut GlyphPages, instances: &[GlyphInstance]) -> usize {
        let mut written = 0usize;
        self.pages.retain(|slot, _| pages.pages.iter().any(|p| p.slot == *slot));
        for page in &mut pages.pages {
            let atlas = &mut page.atlas;
            let fits = self.pages.get(&page.slot).is_some_and(|t| {
                let s = t.texture.size();
                (s.width, s.height) == atlas.size()
            });
            if fits {
                let Some(dirty) = atlas.dirty_region() else { continue };
                let texture = &self.pages[&page.slot].texture;
                if atlas.upload_to(queue, texture).unwrap_or(false) {
                    written += (dirty.width * dirty.height) as usize;
                }
                continue;
            }
            let texture = atlas.create_texture(device, queue, Some("animation glyph page"));
            written += atlas.pixels().len();
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("animation glyph page"), layout: &self.layout_page, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }] });
            self.pages.insert(page.slot, PageTexture { texture, bind });
        }
        if !instances.is_empty() {
            let bytes = std::mem::size_of_val(instances) as u64;
            if self.instances.as_ref().is_none_or(|b| b.size() < bytes) {
                self.instances = Some(device.create_buffer(&wgpu::BufferDescriptor { label: Some("animation glyph instances"), size: bytes.next_power_of_two(), usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
            }
            // SAFETY: GlyphInstance is #[repr(C)] plain data of f32 fields (no padding, no pointers).
            let raw = unsafe { std::slice::from_raw_parts(instances.as_ptr() as *const u8, bytes as usize) };
            // In encoder order (gpu.rs ordered_write): one renderer may draw several renders into
            // one encoder.
            super::gpu::ordered_write(device, encoder, self.instances.as_ref().unwrap(), 0, raw);
        }
        written
    }

    /// A page slot's bind group (None when it has no texture: nothing to draw from it).
    pub(crate) fn page(&self, slot: u64) -> Option<&wgpu::BindGroup> {
        self.pages.get(&slot).map(|t| &t.bind)
    }
}
