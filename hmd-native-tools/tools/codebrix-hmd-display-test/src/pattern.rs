//! The stereo test pattern: application-side rendering, written only with wgpu API that the
//! wgpu-native C API also offers (render pipeline, WGSL, uniform buffers, render passes,
//! pass timestamp writes).
//!
//! Each eye shows a grid, a centre cross, a thick border and a large letter in the eye's
//! colour (left: red "L", right: blue "R"), plus moving parts that make tearing and
//! stutter visible: a white bar sweeping across, a bar sweeping down, a square that flips
//! black/white every frame and a binary frame counter.

use codebrix_hmd_display::wgpu;
use codebrix_hmd_display::{Eye, Frame};

const SHADER: &str = r#"
struct Params {
    size: vec2<f32>,
    time: f32,
    eye: u32,
    frame: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};
@group(0) @binding(0) var<uniform> p: Params;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
}

fn in_rect(q: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>) -> bool {
    return all(q >= lo) && all(q < hi);
}

fn segment_distance(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let t = clamp(dot(q - a, ab) / dot(ab, ab), 0.0, 1.0);
    return length(q - (a + t * ab));
}

// The letter in a 360 x 600 box, strokes 90 wide; g is the position inside the box.
fn letter(g: vec2<f32>, right_eye: bool) -> bool {
    if (!in_rect(g, vec2<f32>(0.0), vec2<f32>(360.0, 600.0))) {
        return false;
    }
    let stem = g.x < 90.0;
    if (!right_eye) {
        return stem || g.y >= 510.0;
    }
    let top = g.y < 90.0 && g.x < 300.0;
    let middle = g.y >= 255.0 && g.y < 345.0 && g.x < 300.0;
    let bowl = g.x >= 270.0 && g.y < 345.0;
    let leg = segment_distance(g, vec2<f32>(150.0, 345.0), vec2<f32>(315.0, 600.0)) < 45.0;
    return stem || top || middle || bowl || leg;
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let q = pos.xy;
    let s = p.size;
    let right_eye = p.eye == 1u;
    let eye_colour = select(vec3<f32>(1.0, 0.12, 0.08), vec3<f32>(0.1, 0.35, 1.0), right_eye);
    var c = vec3<f32>(0.06);

    // Grid every 80 pixels, and a yellow centre cross.
    let g = q % vec2<f32>(80.0);
    if (g.x < 2.0 || g.y < 2.0) {
        c = vec3<f32>(0.55);
    }
    if (abs(q.x - s.x * 0.5) < 3.0 || abs(q.y - s.y * 0.5) < 3.0) {
        c = vec3<f32>(1.0, 0.9, 0.0);
    }

    // The letter, centred.
    if (letter(q - (s * 0.5 - vec2<f32>(180.0, 300.0)), right_eye)) {
        c = eye_colour;
    }

    // Moving parts: a vertical bar sweeping right (2 s), a horizontal bar sweeping down (3 s).
    let bar_x = fract(p.time * 0.5) * s.x;
    if (abs(q.x - bar_x) < 12.0) {
        c = vec3<f32>(1.0);
    }
    let bar_y = fract(p.time / 3.0) * s.y;
    if (abs(q.y - bar_y) < 8.0) {
        c = vec3<f32>(0.2, 1.0, 0.3);
    }

    // Thick border in the eye's colour.
    let b = 48.0;
    if (q.x < b || q.y < b || q.x >= s.x - b || q.y >= s.y - b) {
        c = eye_colour;
    }

    // Square flipping black/white every frame, then a 16-bit binary frame counter.
    let origin = vec2<f32>(b + 24.0);
    if (in_rect(q, origin, origin + vec2<f32>(96.0))) {
        c = select(vec3<f32>(0.0), vec3<f32>(1.0), (p.frame & 1u) == 0u);
    }
    let cell = (q - origin - vec2<f32>(120.0, 0.0)) / 40.0;
    if (cell.x >= 0.0 && cell.x < 16.0 && cell.y >= 0.0 && cell.y < 1.0 && fract(cell.x) < 0.85) {
        let bit = 15u - u32(cell.x);
        c = select(vec3<f32>(0.15), vec3<f32>(1.0, 0.6, 0.0), ((p.frame >> bit) & 1u) == 1u);
    }
    return vec4<f32>(c, 1.0);
}
"#;

/// Size of `Params` in the shader.
const PARAMS_BYTES: u64 = 32;

/// The pipeline and per-eye uniforms of the test pattern.
pub struct TestPattern {
    pipeline: wgpu::RenderPipeline,
    uniforms: [wgpu::Buffer; 2],
    bind_groups: [wgpu::BindGroup; 2],
    size: [f32; 2],
}

impl TestPattern {
    /// Builds the pattern for eye targets of the given format and size.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test pattern"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("test pattern"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(PARAMS_BYTES),
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("test pattern"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("test pattern"),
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
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = Eye::BOTH.map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("test pattern params"),
                size: PARAMS_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let bind_groups = [0, 1].map(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("test pattern"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms[i].as_entire_binding() }],
            })
        });
        Self { pipeline, uniforms, bind_groups, size: [width as f32, height as f32] }
    }

    /// Records both eyes of one frame (one render pass per eye layer).
    pub fn render(&self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &Frame, time_s: f32) -> wgpu::CommandBuffer {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("test pattern") });
        for eye in Eye::BOTH {
            let i = eye.layer() as usize;
            let mut params = Vec::with_capacity(PARAMS_BYTES as usize);
            params.extend_from_slice(&self.size[0].to_le_bytes());
            params.extend_from_slice(&self.size[1].to_le_bytes());
            params.extend_from_slice(&time_s.to_le_bytes());
            params.extend_from_slice(&eye.layer().to_le_bytes());
            params.extend_from_slice(&(frame.index() as u32).to_le_bytes());
            params.resize(PARAMS_BYTES as usize, 0);
            queue.write_buffer(&self.uniforms[i], 0, &params);

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if eye == Eye::Left { "left eye" } else { "right eye" }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: frame.eye_view(eye),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: frame.app_timestamp_writes(eye == Eye::Left, eye == Eye::Right),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_groups[i], &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.finish()
    }
}
