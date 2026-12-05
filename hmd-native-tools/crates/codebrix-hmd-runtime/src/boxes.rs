//! A simple instanced box renderer with a sky, an endless textured ground plane and fog:
//! enough for placeholder scenes, large text made of boxes, and indicators. Restructured
//! from `hmd-demo`'s scene renderer.
//!
//! It uses only basic wgpu features (render pipelines, WGSL, vertex/index/instance
//! buffers, uniform buffers, depth textures, one render pass per eye, pass timestamp
//! writes); no multiview.
//!
//! Two instance lists are drawn: a **static** one, uploaded when it changes (a level's
//! fixed scenery), and a **dynamic** one, written every frame (moving things, text,
//! indicators). An [`Environment`] sets the sky, ground, fog and a full-view fade.

use codebrix_hmd_core::glam::{Mat4, Quat, Vec3, Vec4};
use codebrix_hmd_display::wgpu;

use crate::app::{EyeTargets, EyeView, Gpu};
use crate::panels::PanelRenderer;

const SHADER: &str = r#"
struct View {
    view_proj: mat4x4<f32>,
    eye_to_world: mat3x3<f32>,
    fov: vec4<f32>,
    size: vec4<f32>,
    eye_pos: vec4<f32>,
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    ground_a: vec4<f32>,
    ground_b: vec4<f32>,
    fog_colour: vec4<f32>,
    fog: vec4<f32>,
    overlay: vec4<f32>,
};
@group(0) @binding(0) var<uniform> view: View;

const LIGHT: vec3<f32> = vec3<f32>(0.37, 0.86, 0.35);

fn fog(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let d = distance(world, view.eye_pos.xyz);
    let f = clamp((d - view.fog.x) / max(view.fog.y - view.fog.x, 0.001), 0.0, 1.0) * view.fog_colour.w;
    return mix(c, view.fog_colour.rgb, f);
}

fn finish(c: vec3<f32>) -> vec4<f32> {
    return vec4<f32>(mix(c, view.overlay.rgb, view.overlay.a), 1.0);
}

struct BoxOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) colour: vec4<f32>,
    @location(2) world: vec3<f32>,
};

@vertex
fn vs_box(
    @location(0) p: vec3<f32>,
    @location(1) n: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) colour: vec4<f32>,
) -> BoxOut {
    let model = mat4x4<f32>(m0, m1, m2, m3);
    let world = model * vec4<f32>(p, 1.0);
    var o: BoxOut;
    o.pos = view.view_proj * world;
    o.normal = normalize((model * vec4<f32>(n, 0.0)).xyz);
    o.colour = colour;
    o.world = world.xyz;
    return o;
}

@fragment
fn fs_box(i: BoxOut) -> @location(0) vec4<f32> {
    var lit = i.colour.a;
    // Alpha above 3.5 marks a see-through box (screen-door transparency, see
    // `see_through`): only the pixels of a 4 x 4 ordered dither below the coverage are
    // drawn (at most 40 %), lit; the rest let the scene show through.
    if (lit > 3.5) {
        let coverage = clamp(lit - 4.0, 0.0, 1.0) * 0.4;
        let px = u32(i.pos.x) % 4u;
        let py = u32(i.pos.y) % 4u;
        var bayer = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
        if ((bayer[py * 4u + px] + 0.5) / 16.0 >= coverage) {
            discard;
        }
        lit = 1.0;
    } else if (lit > 1.5) {
        // Alpha above 1.5 marks a "ghost": diagonal stripes left out, half of every 2 cm of
        // x + y - z (so 1 cm of every 2 cm measured along a world axis).
        if (fract((i.world.x + i.world.y - i.world.z) * 50.0) < 0.5) {
            discard;
        }
        lit = lit - 2.0;
    }
    let diffuse = max(dot(normalize(i.normal), LIGHT), 0.0);
    let shade = mix(1.0, 0.32 + 0.68 * diffuse + 0.08 * i.normal.x, lit);
    // Unlit boxes (alpha 0: text, indicators) are not fogged either.
    var c = i.colour.rgb * shade;
    if (lit > 0.0) {
        c = fog(c, i.world);
    }
    return finish(c);
}

struct GroundOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_ground(@location(0) p: vec3<f32>) -> GroundOut {
    // A square centred under the eye, so the ground has no edge.
    let w = vec3<f32>(p.x + view.eye_pos.x, 0.0, p.z + view.eye_pos.z);
    var o: GroundOut;
    o.pos = view.view_proj * vec4<f32>(w, 1.0);
    o.world = w;
    return o;
}

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2<f32>(1.0, 0.0));
    let c = hash(i + vec2<f32>(0.0, 1.0));
    let d = hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment
fn fs_ground(i: GroundOut) -> @location(0) vec4<f32> {
    let s = view.ground_b.w;
    let xz = i.world.xz / s;
    // Patches of two colours at two scales: enough texture to see movement over it.
    let n = 0.6 * noise(xz) + 0.3 * noise(xz * 3.7) + 0.1 * noise(xz * 13.0);
    var c = mix(view.ground_a.rgb, view.ground_b.rgb, smoothstep(0.35, 0.65, n));
    c = c * (0.85 + 0.3 * noise(xz * 41.0));
    return finish(fog(c, i.world));
}

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 1.0, 1.0);
}

@fragment
fn fs_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / view.size.xy;
    let t = vec2<f32>(mix(view.fov.x, view.fov.y, uv.x), mix(view.fov.z, view.fov.w, uv.y));
    let dir = normalize(view.eye_to_world * vec3<f32>(t, -1.0));
    let e = dir.y;
    var c = mix(view.sky_horizon.rgb, view.sky_zenith.rgb, smoothstep(0.0, 0.6, max(e, 0.0)));
    // Below the horizon (beyond the ground plane's reach): the fog colour.
    c = mix(c, view.fog_colour.rgb, 1.0 - smoothstep(-0.02, 0.06, e));
    return finish(c);
}
"#;

/// One box instance: model matrix (unit cube to world) and colour. The colour's alpha says
/// how much the box is lit (0: its full colour, unlit and unfogged); 2 is added for a
/// striped "ghost" ([`ghost`]); 4 plus the coverage marks a see-through box
/// ([`see_through`], always lit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    /// Unit cube (centred on the origin, edge 1) to world.
    pub model: Mat4,
    /// Colour and lighting amount.
    pub colour: Vec4,
}

impl Instance {
    /// An instance that covers no pixels.
    pub const NONE: Instance = Instance { model: Mat4::ZERO, colour: Vec4::ZERO };
}

/// A lit box with its centre at `center` and extents `size` along the axes `x`, `y`, `z`.
pub fn oriented_box(center: Vec3, x: Vec3, y: Vec3, z: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
    Instance {
        model: Mat4::from_cols((x * size.x).extend(0.0), (y * size.y).extend(0.0), (z * size.z).extend(0.0), center.extend(1.0)),
        colour: Vec4::new(colour[0], colour[1], colour[2], 1.0),
    }
}

/// A lit box turned by `rotation`, centred at `center`, with extents `size`.
pub fn rotated_box(center: Vec3, rotation: Quat, size: Vec3, colour: [f32; 3]) -> Instance {
    oriented_box(center, rotation * Vec3::X, rotation * Vec3::Y, rotation * Vec3::Z, size, colour)
}

/// A lit axis-aligned box.
pub fn axis_box(center: Vec3, size: Vec3, colour: [f32; 3]) -> Instance {
    oriented_box(center, Vec3::X, Vec3::Y, Vec3::Z, size, colour)
}

/// The same box shown in its full colour, without lighting or fog.
pub fn unlit(mut instance: Instance) -> Instance {
    instance.colour.w = 0.0;
    instance
}

/// The same box drawn see-through: a screen-door pattern (a 4 x 4 ordered dither in
/// screen pixels, no blending, so it needs no sorting and draws in the same opaque pass)
/// covers `coverage` (0 to 1) of 40 % of its pixels; lit. Meant for the controllers' camera
/// "ghosts" during activation (`codebrix_hmd_tracking::controllers::GhostPose`): unmistakably
/// unlike a striped parked picture ([`ghost`]) and a solid active controller.
pub fn see_through(mut instance: Instance, coverage: f32) -> Instance {
    instance.colour.w = 4.0 + coverage.clamp(0.0, 1.0);
    instance
}

/// The same box drawn as a striped "ghost" (diagonal stripes left out).
pub fn ghost(mut instance: Instance) -> Instance {
    if instance.colour.w <= 1.0 {
        instance.colour.w += 2.0;
    }
    instance
}

/// Sky, ground, fog and a full-view fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    /// Sky colour straight up.
    pub sky_zenith: [f32; 3],
    /// Sky colour at the horizon.
    pub sky_horizon: [f32; 3],
    /// Ground colours (two, in patches).
    pub ground: [[f32; 3]; 2],
    /// Size of the ground's patches, metres.
    pub ground_scale: f32,
    /// Fog colour.
    pub fog_colour: [f32; 3],
    /// Fog starts at this distance, metres.
    pub fog_start: f32,
    /// Fog is at its strongest from this distance, metres.
    pub fog_end: f32,
    /// Strongest fog, 0 to 1.
    pub fog_max: f32,
    /// A colour mixed over the whole view (rgb, amount 0 to 1), for fades.
    pub overlay: [f32; 4],
}

impl Default for Environment {
    /// A grey-blue sky over a grey ground, light fog.
    fn default() -> Self {
        Self {
            sky_zenith: [0.25, 0.42, 0.75],
            sky_horizon: [0.8, 0.85, 0.9],
            ground: [[0.3, 0.3, 0.3], [0.38, 0.38, 0.36]],
            ground_scale: 2.0,
            fog_colour: [0.8, 0.85, 0.9],
            fog_start: 30.0,
            fog_end: 150.0,
            fog_max: 0.75,
            overlay: [0.0; 4],
        }
    }
}

fn instance_floats(list: &[Instance], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(list.len() * 20);
    for i in list {
        out.extend_from_slice(&i.model.to_cols_array());
        out.extend_from_slice(&i.colour.to_array());
    }
}

/// Unit cube: 24 vertices (position, normal) and 36 indices.
fn cube() -> (Vec<f32>, Vec<u16>) {
    let faces = [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::NEG_Y, Vec3::NEG_Z, Vec3::X),
        (Vec3::Z, Vec3::Y, Vec3::NEG_X),
        (Vec3::NEG_Z, Vec3::Y, Vec3::X),
    ];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (n, up, right) in faces {
        let base = (vertices.len() / 6) as u16;
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = (n + right * s + up * t) * 0.5;
            vertices.extend_from_slice(&[p.x, p.y, p.z, n.x, n.y, n.z]);
        }
        if right.cross(up).dot(n) > 0.0 {
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    (vertices, indices)
}

fn bytes_of(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn buffer_with(device: &wgpu::Device, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    let mut padded = bytes.to_vec();
    padded.resize(bytes.len().next_multiple_of(4).max(4), 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: padded.len() as u64, usage, mapped_at_creation: true });
    buffer.slice(..).get_mapped_range_mut().copy_from_slice(&padded);
    buffer.unmap();
    buffer
}

/// The depth format of the box renderer's passes (for a [`PanelRenderer`] drawn in them).
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const UNIFORM_FLOATS: usize = 16 + 12 + 4 * 10;
const INSTANCE_BYTES: u64 = 80;

/// A growable instance buffer.
struct InstanceBuffer {
    buffer: wgpu::Buffer,
    capacity: usize,
    count: u32,
}

impl InstanceBuffer {
    fn new(device: &wgpu::Device, capacity: usize) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("codebrix-hmd-runtime boxes"),
            size: capacity as u64 * INSTANCE_BYTES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { buffer, capacity, count: 0 }
    }

    fn write(&mut self, gpu: &Gpu<'_>, floats: &[f32]) {
        let n = floats.len() / 20;
        if n > self.capacity {
            *self = Self::new(gpu.device, n.next_power_of_two());
        }
        if n > 0 {
            gpu.queue.write_buffer(&self.buffer, 0, &bytes_of(floats));
        }
        self.count = n as u32;
    }
}

/// The box renderer's GPU state.
pub struct BoxRenderer {
    box_pipeline: wgpu::RenderPipeline,
    ground_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    uniforms: [wgpu::Buffer; 2],
    bind_groups: [wgpu::BindGroup; 2],
    cube_vertices: wgpu::Buffer,
    cube_indices: wgpu::Buffer,
    cube_index_count: u32,
    static_boxes: InstanceBuffer,
    dynamic_boxes: InstanceBuffer,
    ground: wgpu::Buffer,
    depth: Option<((u32, u32), wgpu::TextureView)>,
    scratch: Vec<f32>,
    /// The environment drawn.
    pub environment: Environment,
    /// Whether the ground plane is drawn.
    pub ground_visible: bool,
}

impl BoxRenderer {
    /// Builds the renderer for eye textures of the GPU's eye format.
    pub fn new(gpu: &Gpu<'_>) -> Self {
        let device = gpu.device;
        let module =
            device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-runtime boxes"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-runtime view"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("codebrix-hmd-runtime boxes"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let depth = |write: bool, compare| {
            Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        let format = gpu.eye_format;
        let pipeline = |label: &str,
                        vs: &str,
                        fs: &str,
                        buffers: &[wgpu::VertexBufferLayout],
                        depth_stencil: Option<wgpu::DepthStencilState>,
                        cull: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { cull_mode: cull, ..Default::default() },
                depth_stencil,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let cube_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
        ];
        let instance_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 3 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 32, shader_location: 4 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 48, shader_location: 5 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 64, shader_location: 6 },
        ];
        let box_buffers = [
            wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Vertex, attributes: &cube_attributes },
            wgpu::VertexBufferLayout { array_stride: INSTANCE_BYTES, step_mode: wgpu::VertexStepMode::Instance, attributes: &instance_attributes },
        ];
        let ground_attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
        let ground_buffers = [wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &ground_attributes }];
        let box_pipeline =
            pipeline("codebrix-hmd-runtime boxes", "vs_box", "fs_box", &box_buffers, depth(true, wgpu::CompareFunction::Less), Some(wgpu::Face::Back));
        let ground_pipeline =
            pipeline("codebrix-hmd-runtime ground", "vs_ground", "fs_ground", &ground_buffers, depth(true, wgpu::CompareFunction::Less), None);
        let sky_pipeline = pipeline("codebrix-hmd-runtime sky", "vs_sky", "fs_sky", &[], depth(false, wgpu::CompareFunction::LessEqual), None);
        let uniforms = [0, 1].map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("codebrix-hmd-runtime view"),
                size: (UNIFORM_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        let bind_groups = [0, 1].map(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("codebrix-hmd-runtime view"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms[i].as_entire_binding() }],
            })
        });
        let (cube_v, cube_i) = cube();
        let cube_index_bytes: Vec<u8> = cube_i.iter().flat_map(|i| i.to_le_bytes()).collect();
        let r = 300.0f32;
        let ground_floats = [-r, 0.0, -r, -r, 0.0, r, r, 0.0, r, -r, 0.0, -r, r, 0.0, r, r, 0.0, -r];
        Self {
            box_pipeline,
            ground_pipeline,
            sky_pipeline,
            uniforms,
            bind_groups,
            cube_vertices: buffer_with(device, "codebrix-hmd-runtime cube", &bytes_of(&cube_v), wgpu::BufferUsages::VERTEX),
            cube_indices: buffer_with(device, "codebrix-hmd-runtime cube indices", &cube_index_bytes, wgpu::BufferUsages::INDEX),
            cube_index_count: cube_i.len() as u32,
            static_boxes: InstanceBuffer::new(device, 1024),
            dynamic_boxes: InstanceBuffer::new(device, 4096),
            ground: buffer_with(device, "codebrix-hmd-runtime ground", &bytes_of(&ground_floats), wgpu::BufferUsages::VERTEX),
            depth: None,
            scratch: Vec::new(),
            environment: Environment::default(),
            ground_visible: true,
        }
    }

    /// Replaces the static boxes (uploaded now; drawn every frame until replaced).
    pub fn set_static(&mut self, gpu: &Gpu<'_>, list: &[Instance]) {
        let mut floats = std::mem::take(&mut self.scratch);
        instance_floats(list, &mut floats);
        self.static_boxes.write(gpu, &floats);
        self.scratch = floats;
    }

    /// Replaces the dynamic boxes (call every frame they change).
    pub fn set_dynamic(&mut self, gpu: &Gpu<'_>, list: &[Instance]) {
        let mut floats = std::mem::take(&mut self.scratch);
        instance_floats(list, &mut floats);
        self.dynamic_boxes.write(gpu, &floats);
        self.scratch = floats;
    }

    /// Writes both eyes' view data (call once per frame before drawing; `size` is the size
    /// rendered into: the eye textures' size, or the frame's viewport with a dynamic scale).
    pub fn prepare(&mut self, gpu: &Gpu<'_>, size: (u32, u32), views: &[EyeView; 2]) {
        let e = self.environment;
        for (i, view) in views.iter().enumerate() {
            let mut u = [0.0f32; UNIFORM_FLOATS];
            u[0..16].copy_from_slice(&view.view_proj.to_cols_array());
            for (c, col) in [view.eye_to_world.x_axis, view.eye_to_world.y_axis, view.eye_to_world.z_axis].into_iter().enumerate() {
                u[16 + c * 4..16 + c * 4 + 3].copy_from_slice(&col.to_array());
            }
            u[28..32].copy_from_slice(&view.fov_tangents);
            u[32..36].copy_from_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]);
            u[36..40].copy_from_slice(&view.position.extend(1.0).to_array());
            let rgb = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
            u[40..44].copy_from_slice(&rgb(e.sky_zenith, 1.0));
            u[44..48].copy_from_slice(&rgb(e.sky_horizon, 1.0));
            u[48..52].copy_from_slice(&rgb(e.ground[0], 1.0));
            u[52..56].copy_from_slice(&rgb(e.ground[1], e.ground_scale.max(0.01)));
            u[56..60].copy_from_slice(&rgb(e.fog_colour, e.fog_max));
            u[60..64].copy_from_slice(&[e.fog_start, e.fog_end, 0.0, 0.0]);
            u[64..68].copy_from_slice(&e.overlay);
            gpu.queue.write_buffer(&self.uniforms[i], 0, &bytes_of(&u));
        }
    }

    /// Draws only the boxes (static and dynamic) into a pass another renderer began, for
    /// eye `eye` (0 left, 1 right). The pass must have one colour attachment of the eye
    /// format, one sample, and a [`DEPTH_FORMAT`] depth attachment. Call
    /// [`prepare`](Self::prepare) first.
    pub fn draw_boxes(&self, pass: &mut wgpu::RenderPass<'_>, eye: usize) {
        pass.set_bind_group(0, &self.bind_groups[eye], &[]);
        pass.set_pipeline(&self.box_pipeline);
        pass.set_vertex_buffer(0, self.cube_vertices.slice(..));
        pass.set_index_buffer(self.cube_indices.slice(..), wgpu::IndexFormat::Uint16);
        for boxes in [&self.static_boxes, &self.dynamic_boxes] {
            if boxes.count > 0 {
                pass.set_vertex_buffer(1, boxes.buffer.slice(..));
                pass.draw_indexed(0..self.cube_index_count, 0, 0..boxes.count);
            }
        }
    }

    /// Records both eyes' rendering into `targets`; `panels` (prepared for these views) are
    /// drawn after the boxes, ground and sky.
    pub fn render(&mut self, gpu: &Gpu<'_>, targets: EyeTargets<'_>, views: &[EyeView; 2], panels: Option<&PanelRenderer>) -> wgpu::CommandBuffer {
        let size = targets.size;
        if self.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("codebrix-hmd-runtime depth"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.depth = Some((size, texture.create_view(&Default::default())));
        }
        let viewport = targets.viewport;
        self.prepare(gpu, viewport, views);
        let depth = &self.depth.as_ref().expect("created above").1;
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-runtime boxes") });
        let [left_ts, right_ts] = targets.timestamps;
        for (i, timestamps) in [left_ts, right_ts].into_iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if i == 0 { "codebrix-hmd-runtime left eye" } else { "codebrix-hmd-runtime right eye" }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: targets.views[i],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: timestamps,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, viewport.0 as f32, viewport.1 as f32, 0.0, 1.0);
            self.draw_boxes(&mut pass, i);
            if self.ground_visible {
                pass.set_pipeline(&self.ground_pipeline);
                pass.set_vertex_buffer(0, self.ground.slice(..));
                pass.draw(0..6, 0..1);
            }
            pass.set_pipeline(&self.sky_pipeline);
            pass.draw(0..3, 0..1);
            if let Some(p) = panels {
                p.draw(&mut pass, i);
            }
        }
        encoder.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_faces_wind_counter_clockwise_from_outside() {
        let (v, i) = cube();
        for tri in i.chunks(3) {
            let p = |k: u16| Vec3::new(v[k as usize * 6], v[k as usize * 6 + 1], v[k as usize * 6 + 2]);
            let n = Vec3::new(v[tri[0] as usize * 6 + 3], v[tri[0] as usize * 6 + 4], v[tri[0] as usize * 6 + 5]);
            let face = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            assert!(face.dot(n) > 0.0);
        }
    }

    #[test]
    fn boxes_have_the_asked_size_and_place() {
        let b = rotated_box(Vec3::new(1.0, 2.0, 3.0), Quat::from_rotation_y(0.5), Vec3::new(0.2, 0.4, 0.6), [1.0, 0.0, 0.0]);
        assert!((b.model.transform_point3(Vec3::ZERO) - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-6);
        assert!((b.model.x_axis.truncate().length() - 0.2).abs() < 1e-6);
        assert_eq!(unlit(b).colour.w, 0.0);
        assert_eq!(ghost(b).colour.w, 3.0);
        assert_eq!(ghost(ghost(b)).colour.w, 3.0);
    }
}
