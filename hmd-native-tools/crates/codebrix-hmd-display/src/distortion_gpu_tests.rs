//! Runs the lens-correction pass on a headless Vulkan device (no headset needed) and checks
//! every sampled position against the CPU optics, with and without reprojection.

use codebrix_hmd_core::glam::{DVec2, DVec3, Mat3, Quat};
use codebrix_hmd_core::{EyeOptics, StereoOptics};

use crate::compositor::{CompositePass, Content, Warp};
use crate::display::block_on;
use crate::distortion::tests::odyssey_optics;
use crate::distortion::{DistortionMethod, LensCompositor};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some(Gpu { device, queue })
}

/// Eye images of `texture` texels whose top-left `size` texels hold their own `u` (or `v`)
/// coordinate within that part in all colour channels, and every other texel 9.0 (the rest
/// of a texture made for a larger render scale).
fn coordinate_eyes_in(gpu: &Gpu, texture: (u32, u32), size: (u32, u32), vertical: bool) -> wgpu::TextureView {
    let (w, h) = texture;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for layer in 0..2 {
        let mut bytes = Vec::with_capacity((w * h * 16) as usize);
        for y in 0..h {
            for x in 0..w {
                let c = if x >= size.0 || y >= size.1 {
                    9.0
                } else if vertical {
                    (y as f32 + 0.5) / size.1 as f32
                } else {
                    (x as f32 + 0.5) / size.0 as f32
                };
                for v in [c, c, c, 1.0f32] {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 16), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// Runs the pass into a float target of `target` pixels and reads it back (RGBA per pixel).
fn run(gpu: &Gpu, optics: &StereoOptics, method: DistortionMethod, eyes: &wgpu::TextureView, target: [u32; 2], warp: &Warp, content: Content) -> Vec<[f32; 4]> {
    // Filterable 32-bit float textures need a feature; sample the 32-bit data through a
    // 16-bit copy instead.
    let format = wgpu::TextureFormat::Rgba32Float;
    let half = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: eyes.texture().width(), height: eyes.texture().height(), depth_or_array_layers: 2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    convert(gpu, eyes, &half);
    let half_view = half.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let compositor = LensCompositor::new(&gpu.device, &half_view, format, target, optics, method);
    compositor.update(&gpu.queue, warp, content);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: target[0], height: target[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let row = target[0] * 16;
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded * target[1]),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    compositor.encode(&mut encoder, &texture.create_view(&Default::default()), None);
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(target[1]) },
        },
        wgpu::Extent3d { width: target[0], height: target[1], depth_or_array_layers: 1 },
    );
    gpu.queue.submit([encoder.finish()]);
    readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = readback.get_mapped_range(..);
    let mut out = Vec::with_capacity((target[0] * target[1]) as usize);
    for y in 0..target[1] {
        let line = &data[(y * padded) as usize..(y * padded + row) as usize];
        for px in line.as_chunks::<16>().0 {
            let f = |i: usize| f32::from_le_bytes([px[i], px[i + 1], px[i + 2], px[i + 3]]);
            out.push([f(0), f(4), f(8), f(12)]);
        }
    }
    out
}

/// Copies a 32-bit float array texture into a 16-bit float one with a trivial pass.
fn convert(gpu: &Gpu, source: &wgpu::TextureView, target: &wgpu::Texture) {
    const SHADER: &str = r#"
@group(0) @binding(0) var src: texture_2d_array<f32>;
struct Layer { layer: u32, _a: u32, _b: u32, _c: u32 };
@group(0) @binding(1) var<uniform> l: Layer;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let q = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(src, vec2<u32>(p.xy), l.layer, 0);
}
"#;
    let device = &gpu.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba16Float.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    for layer in 0..2u32 {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        let mut bytes = [0u8; 16];
        bytes[..4].copy_from_slice(&layer.to_le_bytes());
        uniform.slice(..).get_mapped_range_mut().copy_from_slice(&bytes);
        uniform.unmap();
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(source) },
                wgpu::BindGroupEntry { binding: 1, resource: uniform.as_entire_binding() },
            ],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: layer,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([encoder.finish()]);
}

/// The eye texture coordinate colour `channel` of panel point `p` samples after the
/// direction is turned by `m`, or `None` where the pass outputs black.
fn expected_uv(eye: &EyeOptics, channel: usize, p: DVec2, m: Mat3) -> Option<DVec2> {
    let t = eye.panel_to_tangent(channel, p);
    let d = m.as_dmat3() * DVec3::new(t.x, t.y, -1.0);
    if d.z > -1e-3 {
        return None;
    }
    let uv = eye.fov.tangent_to_uv(DVec2::new(d.x / -d.z, d.y / -d.z));
    (uv.cmpge(DVec2::splat(0.0)).all() && uv.cmple(DVec2::splat(1.0)).all()).then_some(uv)
}

/// Compares the pass output with the CPU optics at every 9th target pixel.
fn check(optics: &StereoOptics, method: DistortionMethod, warp: &Warp, tolerance: f64) {
    check_in(optics, method, warp, tolerance, (1440, 1600));
}

/// [`check`] with eye images rendered into the top-left 1440 x 1600 texels of textures of
/// `texture` texels (a dynamic render scale's frame in a texture made for a larger scale).
fn check_in(optics: &StereoOptics, method: DistortionMethod, warp: &Warp, tolerance: f64, texture: (u32, u32)) {
    let Some(gpu) = gpu() else {
        eprintln!("skipped: no Vulkan adapter on this machine");
        return;
    };
    // Half the panel's resolution, so the scaling from target to calibration pixels is
    // exercised too.
    let target = [1440u32, 800];
    let eye_size = (1440, 1600);
    let scale = 2.0;
    for vertical in [false, true] {
        let eyes = coordinate_eyes_in(&gpu, texture, eye_size, vertical);
        let content = Content { size: [eye_size.0, eye_size.1], texture: [texture.0, texture.1] };
        let out = run(&gpu, optics, method, &eyes, target, warp, content);
        let mut checked = 0;
        let mut worst: f64 = 0.0;
        for y in (0..target[1]).step_by(9) {
            for x in (0..target[0]).step_by(9) {
                let px = out[(y * target[0] + x) as usize];
                let p = DVec2::new((f64::from(x) + 0.5) * scale, (f64::from(y) + 0.5) * scale);
                let eye_index = usize::from(p.x >= 1440.0);
                let eye = &optics.eyes[eye_index];
                // Stay a few pixels clear of the soft edge of the visible circle.
                let inside = p.distance(eye.visible_center) < eye.visible_radius - 3.0;
                let outside = p.distance(eye.visible_center) > eye.visible_radius + 3.0;
                if outside {
                    assert_eq!(&px[..3], &[0.0; 3], "outside the visible area at ({x}, {y})");
                    continue;
                }
                if !inside {
                    continue;
                }
                let m = warp.eyes[eye_index][0].lerp_rows(&warp.eyes[eye_index][1], p.y / 1600.0);
                for (channel, value) in px.iter().take(3).enumerate() {
                    if let Some(uv) = expected_uv(eye, channel, p, m) {
                        let expected = if vertical { uv.y } else { uv.x };
                        let error = (f64::from(*value) - expected).abs();
                        worst = worst.max(error);
                        assert!(error < tolerance, "({x}, {y}) channel {channel}: {value} vs {expected}");
                        checked += 1;
                    }
                }
            }
        }
        eprintln!("{method:?}: checked {checked} samples, worst uv error {worst:.5}");
        assert!(checked > 10_000);
    }
}

trait LerpRows {
    fn lerp_rows(&self, other: &Mat3, f: f64) -> Mat3;
}

impl LerpRows for Mat3 {
    fn lerp_rows(&self, other: &Mat3, f: f64) -> Mat3 {
        let f = f.clamp(0.0, 1.0) as f32;
        *self * (1.0 - f) + *other * f
    }
}

#[test]
fn mesh_pass_samples_where_the_optics_say() {
    // One eye texel is 1/1440 = 0.0007 in u; allow a little less than one texel (the eye
    // images store their coordinates as 16-bit floats, 0.0005 apart near 1).
    check(&odyssey_optics(), DistortionMethod::Mesh, &Warp::IDENTITY, 0.0006);
}

#[test]
fn per_pixel_pass_samples_where_the_optics_say() {
    check(&odyssey_optics(), DistortionMethod::PerPixel, &Warp::IDENTITY, 0.0006);
}

#[test]
fn a_frame_rendered_into_part_of_a_larger_texture_is_sampled_from_that_part_only() {
    // A dynamic render scale: the texture is made for scale 1.4, the frame used 1.0.
    let optics = odyssey_optics();
    check_in(&optics, DistortionMethod::PerPixel, &Warp::IDENTITY, 0.0006, (2016, 2240));
    check_in(&optics, DistortionMethod::Mesh, &Warp::IDENTITY, 0.0006, (2016, 2240));
    let edge = Content { size: [1008, 1120], texture: [2016, 2240] }.uniform();
    assert_eq!(edge[..2], [0.5, 0.5]);
    assert!((edge[2] - (0.5 - 0.5 / 2016.0)).abs() < 1e-7);
    assert_eq!(Content::whole([2016, 2240]).uniform(), [1.0; 4]);
}

#[test]
fn reprojection_turns_the_image_by_the_head_rotation() {
    // Rendered facing yaw 0; by display time the head has turned 10 degrees to the left
    // (and the panel's bottom row lights up when it has turned 11).
    let top = Mat3::from_quat(Quat::from_rotation_y(10f32.to_radians()));
    let bottom = Mat3::from_quat(Quat::from_rotation_y(11f32.to_radians()));
    let warp = Warp { eyes: [[top, bottom]; 2] };
    let optics = odyssey_optics();
    check(&optics, DistortionMethod::Mesh, &warp, 0.0006);
    check(&optics, DistortionMethod::PerPixel, &warp, 0.0006);

    // Physical sense, from the same maths: what was rendered straight ahead must now be
    // seen 10 degrees to the right of straight ahead (the world stays put while the head
    // turns left).
    let eye = &optics.eyes[0];
    let ahead_u = eye.fov.tangent_to_uv(DVec2::ZERO).x;
    let row = eye.tangent_to_panel(1, DVec2::ZERO).unwrap().y;
    let mut seen_at = None;
    for x in 0..1440 {
        let p = DVec2::new(f64::from(x) + 0.5, row);
        if let Some(uv) = expected_uv(eye, 1, p, top)
            && uv.x >= ahead_u
        {
            seen_at = Some(eye.panel_to_tangent(1, p).x);
            break;
        }
    }
    let tangent = seen_at.expect("found");
    assert!((tangent.atan().to_degrees() - 10.0).abs() < 0.1, "{}", tangent.atan().to_degrees());
}

/// GPU cost of the lens-correction pass for both methods and several mesh cell sizes, drawn
/// offscreen into a panel-sized sRGB target from 1728x1920 eye images (render scale 1.2).
/// Run with `cargo test -p codebrix-hmd-display --release -- --ignored --nocapture correction_cost`.
#[test]
#[ignore]
fn correction_cost() {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let Ok(adapter) = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())) else {
        eprintln!("skipped: no Vulkan adapter");
        return;
    };
    if !adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        eprintln!("skipped: no timestamp queries");
        return;
    }
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))
    .expect("device");
    let optics = odyssey_optics();
    let eyes = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 1728, height: 1920, depth_or_array_layers: 2 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // Noise-like content so texture caching is not flattered by flat colour.
    let texels: Vec<u8> = (0..1728u32 * 1920 * 4).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    for layer in 0..2 {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &eyes, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All },
            &texels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1728 * 4), rows_per_image: Some(1920) },
            wgpu::Extent3d { width: 1728, height: 1920, depth_or_array_layers: 1 },
        );
    }
    let eye_array = eyes.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 2880, height: 1600, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());
    let period = f64::from(queue.get_timestamp_period());
    let runs: Vec<(String, DistortionMethod, f64)> = [8.0, 12.0, 16.0, 24.0, 32.0]
        .into_iter()
        .map(|c| (format!("mesh, {c} px cells"), DistortionMethod::Mesh, c))
        .chain([("per pixel".to_string(), DistortionMethod::PerPixel, 8.0)])
        .collect();
    for (name, method, cell) in runs {
        let compositor = LensCompositor::with_mesh_cell(&device, &eye_array, format, [2880, 1600], &optics, method, cell);
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let mut times = Vec::new();
        for i in 0..240 {
            let readback = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut encoder = device.create_command_encoder(&Default::default());
            compositor.encode(
                &mut encoder,
                &target_view,
                Some(wgpu::RenderPassTimestampWrites { query_set: &set, beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) }),
            );
            encoder.resolve_query_set(&set, 0..2, &resolve, 0);
            encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, Some(16));
            queue.submit([encoder.finish()]);
            readback.map_async(wgpu::MapMode::Read, .., |r| r.expect("map"));
            device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            let t: Vec<u64> = readback.get_mapped_range(..).as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
            if i >= 40 {
                times.push((t[1] - t[0]) as f64 * period / 1e6);
            }
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let error = if method == DistortionMethod::Mesh { format!(", worst sampling error {:.2} eye texels", crate::distortion::tests::mesh_error_texels(&optics, cell)) } else { String::new() };
        eprintln!("{name}: mean {mean:.3} ms, median {:.3} ms{error}", times[times.len() / 2]);
    }
}
