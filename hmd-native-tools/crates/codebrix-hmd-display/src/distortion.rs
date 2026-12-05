// The per-pixel evaluation of the WMR "Polynomial3K" model in the shader
// below (panel pixel -> radially scaled pixel -> inverse affine -> viewing
// direction) follows Monado (https://gitlab.freedesktop.org/monado/monado),
// commit af5f17c441edfd145ceabe02d36177ecdf19de5f, file
// src/xrt/auxiliary/util/u_distortion_mesh.c (u_compute_distortion_poly_3k;
// Copyright 2019-2021, Collabora, Ltd.), licensed under the Boost Software
// License 1.0 (BSL-1.0). See THIRD-PARTY-NOTICES.txt in the workspace root.

//! The lens-correction compositing pass, with rotational reprojection.
//!
//! For each panel pixel and each colour channel the pass finds the viewing
//! direction that channel shows through the lens, turns it by the head
//! rotation between rendering and display (reprojection), and samples the eye
//! image there. Pixels outside the eye's visible area stay black.
//!
//! Two ways of finding the viewing directions are implemented:
//!
//! * [`DistortionMethod::Mesh`]: the directions are computed on the CPU from
//!   the model-independent [`EyeOptics`] at the corners of a grid of cells
//!   and interpolated by the rasteriser. The shader knows nothing about the
//!   distortion model, so a headset with another model needs no shader work.
//! * [`DistortionMethod::PerPixel`]: the shader evaluates the distortion
//!   model for every pixel. Exact, but only for models the shader implements
//!   (currently [`DistortionModel::Polynomial3K`]).

use codebrix_hmd_core::glam::{DVec2, Mat3};
use codebrix_hmd_core::{DistortionModel, EyeOptics, StereoOptics};

use crate::compositor::{CompositePass, Content, Warp};

/// How the lens-correction pass finds where each panel pixel samples the eye
/// image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistortionMethod {
    /// Directions precomputed on the CPU at the corners of a grid
    /// ([`MESH_CELL_PIXELS`] panel pixels per cell) and interpolated.
    Mesh,
    /// The distortion model evaluated for every pixel in the shader.
    PerPixel,
}

/// Size of a cell of the correction mesh, in panel pixels.
///
/// Chosen so that the linear interpolation inside a cell stays below a
/// quarter of an eye-texture pixel from the exact per-pixel mapping on the
/// development headset's calibration (checked by the test
/// `mesh_interpolation_error_is_a_small_fraction_of_a_texel`, which also
/// prints the error for larger cells).
pub const MESH_CELL_PIXELS: f64 = 8.0;

const SHADER: &str = r#"
struct EyeUniform {
    warp_top: mat3x3<f32>,
    warp_bottom: mat3x3<f32>,
    ideal_to_direction: mat3x3<f32>,
    // Tangents of the eye image's edges: left, right, up, down.
    fov: vec4<f32>,
    // Visible circle centre (panel pixels), radius, eye texture layer.
    visible: vec4<f32>,
    // Calibration panel size; scale from target pixels to calibration pixels.
    panel: vec4<f32>,
    // Panel y of the top and bottom rows (rolling scan-out); calibration origin.
    rows: vec4<f32>,
    // Per colour channel: distortion centre (calibration pixels), k1, k2.
    centers: array<vec4<f32>, 3>,
    // k3 per colour channel.
    k3: vec4<f32>,
    // The rendered part of the eye texture (dynamic render scale): its size as fractions
    // of the texture's (x, y) and the largest coordinates that sample only rendered texels.
    content: vec4<f32>,
};

@group(0) @binding(0) var eyes: texture_2d_array<f32>;
@group(0) @binding(1) var eye_sampler: sampler;
@group(0) @binding(2) var<uniform> u: EyeUniform;

// Fraction of a panel pixel covered by the visible circle (1 inside).
fn coverage(p: vec2<f32>) -> f32 {
    return clamp(u.visible.z - distance(p, u.visible.xy) + 0.5, 0.0, 1.0);
}

// The head rotation for this row: rows light up one after another.
fn warp_at(y: f32) -> mat3x3<f32> {
    let f = clamp((y - u.rows.x) / max(u.rows.y - u.rows.x, 1.0), 0.0, 1.0);
    return u.warp_top * (1.0 - f) + u.warp_bottom * f;
}

fn sample_direction(t: vec2<f32>, m: mat3x3<f32>) -> vec4<f32> {
    let d = m * vec3<f32>(t, -1.0);
    if (d.z > -1e-3) {
        return vec4<f32>(0.0);
    }
    let s = d.xy / -d.z;
    let uv = vec2<f32>((s.x - u.fov.x) / (u.fov.y - u.fov.x), (u.fov.z - s.y) / (u.fov.z - u.fov.w));
    if (any(uv < vec2<f32>(-0.002)) || any(uv > vec2<f32>(1.002))) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(eyes, eye_sampler, min(uv * u.content.xy, u.content.zw), i32(u.visible.w), 0.0);
}

fn shade(p: vec2<f32>, cover: f32, red: vec2<f32>, green: vec2<f32>, blue: vec2<f32>) -> vec4<f32> {
    let m = warp_at(p.y);
    let c = vec3<f32>(sample_direction(red, m).r, sample_direction(green, m).g, sample_direction(blue, m).b);
    return vec4<f32>(c * cover, 1.0);
}

struct MeshOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) red: vec2<f32>,
    @location(1) green: vec2<f32>,
    @location(2) blue: vec2<f32>,
};

@vertex
fn vs_mesh(
    @location(0) panel: vec2<f32>,
    @location(1) red: vec2<f32>,
    @location(2) green: vec2<f32>,
    @location(3) blue: vec2<f32>,
) -> MeshOut {
    var o: MeshOut;
    let ndc = panel / u.panel.xy * 2.0 - vec2<f32>(1.0);
    o.pos = vec4<f32>(ndc.x, -ndc.y, 0.0, 1.0);
    o.red = red;
    o.green = green;
    o.blue = blue;
    return o;
}

@fragment
fn fs_mesh(i: MeshOut) -> @location(0) vec4<f32> {
    let p = i.pos.xy * u.panel.zw;
    let cover = coverage(p);
    if (cover <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return shade(p, cover, i.red, i.green, i.blue);
}

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
}

// Polynomial3K: the panel pixel's offset from the distortion centre is
// scaled by 1 + k1 r^2 + k2 r^4 + k3 r^6, then the inverse affine transform
// gives the viewing direction.
fn tangent(p: vec2<f32>, channel: i32) -> vec2<f32> {
    let c = u.centers[channel];
    let q = p - u.rows.zw - c.xy;
    let r2 = dot(q, q);
    let ideal = c.xy + q * (1.0 + r2 * (c.z + r2 * (c.w + r2 * u.k3[channel])));
    let d = u.ideal_to_direction * vec3<f32>(ideal, 1.0);
    return d.xy / -d.z;
}

@fragment
fn fs_pixel(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = pos.xy * u.panel.zw;
    let cover = coverage(p);
    if (cover <= 0.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return shade(p, cover, tangent(p, 0), tangent(p, 1), tangent(p, 2));
}
"#;

/// Floats in one eye's uniform block (see `EyeUniform` in the shader).
const UNIFORM_FLOATS: usize = 3 * 12 + 4 * 4 + 3 * 4 + 4 + 4;

/// One eye's correction mesh: vertices of 8 floats (panel position in
/// calibration pixels, then red, green and blue viewing tangents) and
/// triangle indices.
#[derive(Debug, Clone, Default)]
pub(crate) struct EyeMesh {
    pub(crate) vertices: Vec<[f32; 8]>,
    pub(crate) indices: Vec<u32>,
}

/// Builds the correction mesh of one eye: a grid of square-ish cells over
/// the eye's viewport, leaving out cells that do not touch the visible
/// circle.
pub(crate) fn build_mesh(eye: &EyeOptics, cell: f64) -> EyeMesh {
    let v = eye.viewport;
    let (x0, y0) = (f64::from(v.x), f64::from(v.y));
    let (w, h) = (f64::from(v.width), f64::from(v.height));
    let nx = (w / cell).ceil().max(1.0) as usize;
    let ny = (h / cell).ceil().max(1.0) as usize;
    let corner = |i: usize, j: usize| DVec2::new(x0 + w * i as f64 / nx as f64, y0 + h * j as f64 / ny as f64);
    let mut index_of = vec![None::<u32>; (nx + 1) * (ny + 1)];
    let mut mesh = EyeMesh::default();
    let mut vertex = |mesh: &mut EyeMesh, i: usize, j: usize| -> u32 {
        let slot = &mut index_of[j * (nx + 1) + i];
        if let Some(index) = *slot {
            return index;
        }
        let p = corner(i, j);
        let t = [0, 1, 2].map(|channel| eye.panel_to_tangent(channel, p));
        mesh.vertices.push([
            p.x as f32, p.y as f32, t[0].x as f32, t[0].y as f32, t[1].x as f32, t[1].y as f32, t[2].x as f32,
            t[2].y as f32,
        ]);
        let index = (mesh.vertices.len() - 1) as u32;
        *slot = Some(index);
        index
    };
    for j in 0..ny {
        for i in 0..nx {
            let (a, d) = (corner(i, j), corner(i + 1, j + 1));
            let nearest = eye.visible_center.clamp(a, d);
            if nearest.distance(eye.visible_center) > eye.visible_radius + 1.0 {
                continue;
            }
            let ia = vertex(&mut mesh, i, j);
            let ib = vertex(&mut mesh, i + 1, j);
            let ic = vertex(&mut mesh, i, j + 1);
            let id = vertex(&mut mesh, i + 1, j + 1);
            mesh.indices.extend_from_slice(&[ia, ib, ic, ib, id, ic]);
        }
    }
    mesh
}

/// Per-eye GPU state.
struct EyeState {
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Static part of the uniform block (everything but the warp matrices).
    statics: [f32; UNIFORM_FLOATS],
    mesh: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    /// Viewport in target pixels: x, y, width, height.
    viewport: [f32; 4],
}

/// The lens-correction pass.
pub(crate) struct LensCompositor {
    method: DistortionMethod,
    pipeline: wgpu::RenderPipeline,
    eyes: [EyeState; 2],
}

fn push_mat3(out: &mut [f32], m: Mat3) {
    for (c, col) in [m.x_axis, m.y_axis, m.z_axis].into_iter().enumerate() {
        out[c * 4..c * 4 + 3].copy_from_slice(&col.to_array());
        out[c * 4 + 3] = 0.0;
    }
}

fn floats_to_bytes(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_le_bytes()).collect()
}

impl LensCompositor {
    /// Builds the pass for `optics`, eye images in `eye_array` (a two-layer
    /// 2D array view, left = 0) and a panel target of `target_size` pixels in
    /// `target_format`.
    pub(crate) fn new(
        device: &wgpu::Device,
        eye_array: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        target_size: [u32; 2],
        optics: &StereoOptics,
        method: DistortionMethod,
    ) -> Self {
        Self::with_mesh_cell(device, eye_array, target_format, target_size, optics, method, MESH_CELL_PIXELS)
    }

    /// [`new`](Self::new) with a chosen mesh cell size (panel pixels).
    pub(crate) fn with_mesh_cell(
        device: &wgpu::Device,
        eye_array: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        target_size: [u32; 2],
        optics: &StereoOptics,
        method: DistortionMethod,
        mesh_cell: f64,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("codebrix-hmd-display lens correction"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-display lens correction"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("codebrix-hmd-display eye sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("codebrix-hmd-display lens correction"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let mesh_attributes = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 8, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 16, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 3 },
        ];
        let mesh_buffers = [wgpu::VertexBufferLayout {
            array_stride: 32,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &mesh_attributes,
        }];
        let (vs, fs, buffers): (&str, &str, &[wgpu::VertexBufferLayout]) = match method {
            DistortionMethod::Mesh => ("vs_mesh", "fs_mesh", &mesh_buffers),
            DistortionMethod::PerPixel => ("vs_full", "fs_pixel", &[]),
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-display lens correction"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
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

        let scale = [
            optics.panel_size[0] as f32 / target_size[0] as f32,
            optics.panel_size[1] as f32 / target_size[1] as f32,
        ];
        let eyes = [0usize, 1].map(|index| {
            let eye = &optics.eyes[index];
            let statics = Self::statics(eye, optics.panel_size, scale, index as f32);
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("codebrix-hmd-display lens correction uniforms"),
                size: (UNIFORM_FLOATS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: true,
            });
            {
                let mut initial = statics;
                let identity = Mat3::IDENTITY;
                push_mat3(&mut initial[0..12], identity);
                push_mat3(&mut initial[12..24], identity);
                uniform.slice(..).get_mapped_range_mut().copy_from_slice(&floats_to_bytes(&initial));
            }
            uniform.unmap();
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("codebrix-hmd-display lens correction"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(eye_array) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
                ],
            });
            let mesh = (method == DistortionMethod::Mesh).then(|| {
                let mesh = build_mesh(eye, mesh_cell);
                let vertex_bytes: Vec<u8> = mesh.vertices.iter().flat_map(|v| floats_to_bytes(v)).collect();
                let index_bytes: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
                let buffer = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
                    let b = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some(label),
                        size: bytes.len() as u64,
                        usage,
                        mapped_at_creation: true,
                    });
                    b.slice(..).get_mapped_range_mut().copy_from_slice(bytes);
                    b.unmap();
                    b
                };
                (
                    buffer("codebrix-hmd-display correction mesh vertices", &vertex_bytes, wgpu::BufferUsages::VERTEX),
                    buffer("codebrix-hmd-display correction mesh indices", &index_bytes, wgpu::BufferUsages::INDEX),
                    mesh.indices.len() as u32,
                )
            });
            let v = eye.viewport;
            let viewport = [
                v.x as f32 / scale[0],
                v.y as f32 / scale[1],
                v.width as f32 / scale[0],
                v.height as f32 / scale[1],
            ];
            EyeState { uniform, bind_group, statics, mesh, viewport }
        });
        Self { method, pipeline, eyes }
    }

    /// The parts of an eye's uniform block that never change.
    fn statics(eye: &EyeOptics, panel_size: [u32; 2], scale: [f32; 2], layer: f32) -> [f32; UNIFORM_FLOATS] {
        let mut u = [0.0f32; UNIFORM_FLOATS];
        push_mat3(&mut u[24..36], eye.ideal_to_direction.as_mat3());
        let [l, r, up, down] = eye.fov.tangents().map(|t| t as f32);
        u[36..40].copy_from_slice(&[l, r, up, down]);
        u[40..44].copy_from_slice(&[
            eye.visible_center.x as f32,
            eye.visible_center.y as f32,
            eye.visible_radius as f32,
            layer,
        ]);
        u[44..48].copy_from_slice(&[panel_size[0] as f32, panel_size[1] as f32, scale[0], scale[1]]);
        let v = eye.viewport;
        u[48..52].copy_from_slice(&[
            v.y as f32,
            (v.y + v.height) as f32,
            eye.calibration_origin.x as f32,
            eye.calibration_origin.y as f32,
        ]);
        let mut k3 = [0.0f32; 4];
        for (channel, model) in eye.distortion.iter().enumerate() {
            let base = 52 + channel * 4;
            match *model {
                DistortionModel::Polynomial3K { center, k } => {
                    u[base..base + 4].copy_from_slice(&[center.x, center.y, k[0] as f32, k[1] as f32]);
                    k3[channel] = k[2] as f32;
                }
            }
        }
        u[64..68].copy_from_slice(&k3);
        u[68..72].copy_from_slice(&[1.0; 4]);
        u
    }
}

impl CompositePass for LensCompositor {
    fn update(&self, queue: &wgpu::Queue, warp: &Warp, content: Content) {
        for (index, eye) in self.eyes.iter().enumerate() {
            let mut u = eye.statics;
            push_mat3(&mut u[0..12], warp.eyes[index][0]);
            push_mat3(&mut u[12..24], warp.eyes[index][1]);
            u[68..72].copy_from_slice(&content.uniform());
            queue.write_buffer(&eye.uniform, 0, &floats_to_bytes(&u));
        }
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-display lens correction"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        for eye in &self.eyes {
            pass.set_bind_group(0, &eye.bind_group, &[]);
            match (&eye.mesh, self.method) {
                (Some((vertices, indices, count)), _) => {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*count, 0, 0..1);
                }
                (None, _) => {
                    let [x, y, w, h] = eye.viewport;
                    pass.set_viewport(x, y, w, h, 0.0, 1.0);
                    pass.set_scissor_rect(x.round() as u32, y.round() as u32, w.round() as u32, h.round() as u32);
                    pass.draw(0..3, 0..1);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use codebrix_hmd_core::glam::{Quat, Vec2, Vec3};
    use codebrix_hmd_core::{DisplayCalibration, Eye, HeadsetCalibration, Pose};

    /// The development headset's display calibration (Samsung HMD Odyssey):
    /// panel size, visible areas, affine transforms and per-channel distortion
    /// as stored in its configuration (the test fixture
    /// `crates/codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json`). The eye poses are simplified
    /// stand-ins (no rotation, 33 mm either side of the centre), not the
    /// calibration's `Rt` values; they only place each eye in the head frame,
    /// and the per-eye lens mapping does not use them.
    pub(crate) fn odyssey_optics() -> StereoOptics {
        let poly = |c: [f64; 2], k: [f64; 3]| DistortionModel::Polynomial3K {
            center: Vec2::new(c[0] as f32, c[1] as f32),
            k,
        };
        let display = |eye, a: [f64; 6], vc: [f64; 2], d: [DistortionModel; 3], x: f32| DisplayCalibration {
            eye,
            display_size: [2880, 1600],
            visible_center: Vec2::new(vc[0] as f32, vc[1] as f32),
            visible_radius: 820.0,
            affine: Mat3::from_cols_array(&[a[0], a[1], a[2], a[3], a[4], a[5], 0.0, 0.0, 1.0].map(|v| v as f32)).transpose(),
            distortion: d,
            pose: Pose::new(Quat::IDENTITY, Vec3::new(x, 0.0, 0.0)),
            stated_fov: None,
            stated_vblank_to_photon_latency: None,
        };
        let left = display(
            Eye::Left,
            [907.51062, 0.28923321, 784.94489, 0.0, 907.258, 796.57672],
            [784.94486, 796.57674],
            [
                poly([788.0996552857117, 794.8487472643448], [4.3028069160536495e-07, 1.5215423277540966e-13, 6.918991483785392e-19]),
                poly([788.3367040253202, 793.4622987180464], [4.5233992197566905e-07, 7.570510275131184e-14, 8.753835796665701e-19]),
                poly([788.7242547177735, 795.4593165507797], [5.216741812881628e-07, -1.878892886807959e-13, 1.3272730324490258e-18]),
            ],
            -0.033,
        );
        let right = display(
            Eye::Right,
            [906.16278, -0.12767327, 2093.6833, 0.0, 906.04553, 810.48059],
            [2093.6832, 810.48057],
            [
                poly([2093.8977848362524, 811.0719211221635], [4.091890859280147e-07, 2.1741831557002685e-13, 6.046083139189282e-19]),
                poly([2094.3832521739437, 809.4015970277591], [4.3590803959885385e-07, 1.2816038436156506e-13, 7.995131168662116e-19]),
                poly([2095.3217052130626, 811.0430742810831], [5.122940319412173e-07, -1.5674879234036062e-13, 1.2758483756829968e-18]),
            ],
            0.033,
        );
        StereoOptics::from_calibration(&HeadsetCalibration {
            identity: Default::default(),
            displays: vec![left, right],
            inertial_sensors: vec![],
            cameras: vec![],
        })
        .unwrap()
    }

    /// Interpolates the mesh at a panel point (the rasteriser's linear
    /// interpolation inside the cell's triangle), returning the tangents.
    fn interpolate(eye: &EyeOptics, cell: f64, p: DVec2) -> [DVec2; 3] {
        let v = eye.viewport;
        let (w, h) = (f64::from(v.width), f64::from(v.height));
        let nx = (w / cell).ceil();
        let ny = (h / cell).ceil();
        let (cw, ch) = (w / nx, h / ny);
        let fx = (p.x - f64::from(v.x)) / cw;
        let fy = (p.y - f64::from(v.y)) / ch;
        let (i, j) = (fx.floor(), fy.floor());
        let (s, t) = (fx - i, fy - j);
        let at = |di: f64, dj: f64, channel: usize| {
            eye.panel_to_tangent(channel, DVec2::new(f64::from(v.x) + (i + di) * cw, f64::from(v.y) + (j + dj) * ch))
        };
        [0, 1, 2].map(|c| {
            if s + t <= 1.0 {
                // Triangle (a, b, c): a + s (b - a) + t (c - a).
                at(0.0, 0.0, c) + (at(1.0, 0.0, c) - at(0.0, 0.0, c)) * s + (at(0.0, 1.0, c) - at(0.0, 0.0, c)) * t
            } else {
                // Triangle (b, d, c).
                let (u, w2) = (1.0 - t, 1.0 - s);
                at(1.0, 1.0, c) + (at(0.0, 1.0, c) - at(1.0, 1.0, c)) * w2 + (at(1.0, 0.0, c) - at(1.0, 1.0, c)) * u
            }
        })
    }

    /// How far (in eye-texture pixels at render scale 1, the panel half's
    /// size) the mesh interpolation puts a sample from the exact position.
    pub(crate) fn mesh_error_texels(optics: &StereoOptics, cell: f64) -> f64 {
        let mut worst: f64 = 0.0;
        for eye in &optics.eyes {
            let [l, r, u, d] = eye.fov.tangents();
            let texels = DVec2::new(f64::from(eye.viewport.width) / (r - l), f64::from(eye.viewport.height) / (u - d));
            let v = eye.viewport;
            for y in (0..v.height).step_by(5) {
                for x in (0..v.width).step_by(5) {
                    let p = DVec2::new(f64::from(v.x + x) + 0.5, f64::from(y) + 0.5);
                    if !eye.is_visible(p) {
                        continue;
                    }
                    let approx = interpolate(eye, cell, p);
                    for (channel, a) in approx.iter().enumerate() {
                        let exact = eye.panel_to_tangent(channel, p);
                        worst = worst.max(((*a - exact) * texels).length());
                    }
                }
            }
        }
        worst
    }

    #[test]
    fn mesh_interpolation_error_is_a_small_fraction_of_a_texel() {
        let optics = odyssey_optics();
        for cell in [8.0, 12.0, 16.0, 24.0, 32.0, 48.0] {
            eprintln!("mesh cell {cell} px: worst interpolation error {:.4} eye texels", mesh_error_texels(&optics, cell));
        }
        let error = mesh_error_texels(&optics, MESH_CELL_PIXELS);
        assert!(error < 0.25, "{error}");
    }

    #[test]
    fn mesh_covers_the_visible_area_only() {
        let optics = odyssey_optics();
        for eye in &optics.eyes {
            let mesh = build_mesh(eye, MESH_CELL_PIXELS);
            assert_eq!(mesh.indices.len() % 6, 0);
            let cells = mesh.indices.len() / 6;
            let all = (1440.0 / MESH_CELL_PIXELS).ceil() * (1600.0 / MESH_CELL_PIXELS).ceil();
            assert!((cells as f64) < all && cells as f64 > 0.85 * all, "{cells} of {all}");
            for v in &mesh.vertices {
                assert!(v[0] >= eye.viewport.x as f32 - 1e-3 && v[0] <= (eye.viewport.x + eye.viewport.width) as f32 + 1e-3);
            }
        }
    }
}
