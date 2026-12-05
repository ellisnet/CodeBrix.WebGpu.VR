//! The library's own compositing pass: eye images in, panel image out.
//!
//! Two passes implement [`CompositePass`]: [`CopyCompositor`], a straight copy of each eye
//! layer to its half of the panel (used when no lens optics are given), and the
//! lens-correction pass in `distortion.rs`.

use codebrix_hmd_core::glam::Mat3;

/// The rotation by which each eye's viewing directions are turned before sampling the eye
/// image (rotational reprojection): `eyes[eye][0]` for the panel's top row, `eyes[eye][1]`
/// for its bottom row (rows in between are interpolated). Identity means no reprojection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Warp {
    pub(crate) eyes: [[Mat3; 2]; 2],
}

impl Warp {
    pub(crate) const IDENTITY: Warp = Warp { eyes: [[Mat3::IDENTITY; 2]; 2] };
}

/// The part of the eye texture a frame was rendered into: from the top-left corner, this
/// many texels of the texture's width and height (a dynamic render scale renders into a
/// texture made for the largest scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Content {
    /// Rendered size, texels.
    pub(crate) size: [u32; 2],
    /// The texture's size, texels.
    pub(crate) texture: [u32; 2],
}

impl Content {
    /// The whole texture.
    #[cfg(test)]
    pub(crate) fn whole(texture: [u32; 2]) -> Content {
        Content { size: texture, texture }
    }

    /// The shader's values: the rendered part as fractions of the texture (x, y), and the
    /// largest texture coordinates that sample only rendered texels (z, w).
    pub(crate) fn uniform(&self) -> [f32; 4] {
        let f = |i: usize| self.size[i].min(self.texture[i]) as f32 / self.texture[i].max(1) as f32;
        let edge = |i: usize| if self.size[i] >= self.texture[i] { 1.0 } else { f(i) - 0.5 / self.texture[i].max(1) as f32 };
        [f(0), f(1), edge(0), edge(1)]
    }
}

/// One compositing pass that turns the two-layer eye texture into the panel image.
pub(crate) trait CompositePass {
    /// Sets the reprojection and the part of the eye texture that holds this frame's image
    /// (`content`: the rendered width and height in texels, from the texture's top-left
    /// corner, and the texture's own size; [`Content::uniform`] turns them into the shader's
    /// fractions) for the next [`encode`](Self::encode) (before the submit that carries it).
    /// Passes without reprojection or render scale ignore them.
    fn update(&self, _queue: &wgpu::Queue, _warp: &Warp, _content: Content) {}

    /// Records the pass into `encoder`, writing the whole of `target` (the panel image).
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    );
}

const COPY_SHADER: &str = r#"
@group(0) @binding(0) var eyes: texture_2d_array<f32>;

// One triangle that covers the whole target.
@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}

// Left half of the panel <- layer 0, right half <- layer 1, pixel for pixel.
@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = textureDimensions(eyes);
    let p = vec2<u32>(pos.xy);
    let eye = min(p.x / size.x, 1u);
    let local = vec2<u32>(p.x - eye * size.x, min(p.y, size.y - 1u));
    return textureLoad(eyes, local, eye, 0);
}
"#;

/// Copies eye layer 0 to the left half and layer 1 to the right half of the panel.
pub(crate) struct CopyCompositor {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
}

impl CopyCompositor {
    /// Builds the pass for eye images in `eye_array` (a two-layer 2D array view) and a
    /// panel target in `target_format`.
    pub(crate) fn new(
        device: &wgpu::Device,
        eye_array: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("codebrix-hmd-display copy compositor"),
            source: wgpu::ShaderSource::Wgsl(COPY_SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-display copy compositor"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("codebrix-hmd-display copy compositor"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-display copy compositor"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("codebrix-hmd-display copy compositor"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(eye_array),
            }],
        });
        Self { pipeline, bind_group }
    }
}

impl CompositePass for CopyCompositor {
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-display composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::block_on;

    /// Runs the copy pass on a headless Vulkan device (no headset needed) and checks that each
    /// eye layer lands, pixel for pixel, in its half of the panel image.
    #[test]
    fn copy_pass_places_each_eye_in_its_half() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(desc);
        let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
            eprintln!("skipped: no Vulkan adapter on this machine");
            return;
        };
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("device");
        let (w, h) = (64u32, 48u32);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let eyes = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 2 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // Every texel encodes (eye, x, y) so misplacement shows up exactly.
        for layer in 0..2u32 {
            let texels: Vec<u8> = (0..h)
                .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, layer as u8 * 200 + 10, 255]))
                .collect();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &eyes,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                &texels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
        }
        let eye_array = eyes.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 2 * w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let compositor = CopyCompositor::new(&device, &eye_array, format);
        let row = 2 * w * 4;
        let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(padded * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        compositor.encode(&mut encoder, &target.create_view(&Default::default()), None);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: 2 * w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
        device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let data = readback.get_mapped_range(..);
        for y in 0..h {
            for x in 0..2 * w {
                let i = (y * padded + x * 4) as usize;
                let eye = x / w;
                let expected = [(x - eye * w) as u8, y as u8, eye as u8 * 200 + 10, 255];
                assert_eq!(&data[i..i + 4], &expected, "panel pixel ({x}, {y})");
            }
        }
    }
}
