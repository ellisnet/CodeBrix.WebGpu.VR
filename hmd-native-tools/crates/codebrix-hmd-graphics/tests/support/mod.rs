//! The offscreen proof harness of this crate's GPU tests: the real wgpu path on the machine's
//! Vulkan adapter, both eyes, no display.
//!
//! - The eyes are the Samsung HMD Odyssey's: its profile (the repository's) gives the panel size
//!   (1440 x 1600 per eye at render scale 1), and the stored calibration of the development
//!   headset (codebrix-hmd-wmr's test fixture, serial numbers removed) gives the lens optics: the
//!   eye poses, their separation and the asymmetric fields of view, exactly as the runtime builds
//!   its eye views (near 0.05 m, far 400 m).
//! - A frame drawn in TWO passes renders each eye into its own `Rgba8UnormSrgb` texture, as the
//!   runtime's offscreen mode does (the method of every cost in costs.tsv); with
//!   `CODEBRIX_HMD_PROOF_EYE_LAYERS=1` it renders into the two layers of one texture instead, as
//!   the headset display's eye texture is made (measured: about 0.2 ms dearer in the forest on the
//!   development GPU). A frame drawn in ONE pass (multiview, `Scene::render_eyes`) renders into the
//!   two layers of one texture (layer 0 the left eye), as it must. A capture writes both eyes side
//!   by side (left eye left) as a PNG.
//! - GPU time is measured as the runtime measures it: a timestamp at the beginning of the left
//!   eye's pass and one at the end of the right eye's pass, so a number is the scene's GPU time
//!   for both eyes of one frame.
//! - Images go to `$CODEBRIX_HMD_CAPTURES/graphics-proofs/` when that is set, else to
//!   `codebrix-hmd-graphics-proofs/` in the system's temporary folder; never into the
//!   repository. The costs measured are appended to `costs.tsv` there.
//! - Without a GPU every proof prints SKIPPED and passes. GPU proofs take one lock, so they never
//!   run at the same time (timings would disturb each other).

#![allow(dead_code)]

pub mod cbmd_writer;
pub mod dot_font;
pub mod features;
pub mod figure;
pub mod forest;
pub mod forest_models;
pub mod placeholder;
pub mod png;

/// The model types the test-only CBMD writer writes (this crate's).
pub mod model {
    pub use codebrix_hmd_graphics::glam::Vec3;
    pub use codebrix_hmd_graphics::wgpu;
    pub use codebrix_hmd_graphics::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, ModelData, ModelMaterial, ModelTextureSlot};
}

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use codebrix_hmd_core::glam::{Mat4, Quat, Vec3};
pub use codebrix_hmd_core::Pose;
use codebrix_hmd_core::{HeadsetIdentity, StereoOptics, view_matrix};
use codebrix_hmd_gpu::GpuContext;
use codebrix_hmd_graphics::{EyeCamera, Scene};

/// Near and far planes of the eye projections (the runtime's).
const NEAR_FAR: (f32, f32) = (0.05, 400.0);

static GPU_LOCK: Mutex<()> = Mutex::new(());

/// The folder proofs write to.
pub fn proof_dir() -> PathBuf {
    let dir = match std::env::var("CODEBRIX_HMD_CAPTURES") {
        Ok(d) if !d.is_empty() => PathBuf::from(d).join("graphics-proofs"),
        _ => std::env::temp_dir().join("codebrix-hmd-graphics-proofs"),
    };
    std::fs::create_dir_all(&dir).expect("the proof folder can be made");
    dir
}

/// The Doto font file of the repository's test assets.
pub fn doto_bytes() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto/static/Doto-Regular.ttf")).expect("the Doto test font")
}

/// A GPU proof: the device, the eye textures, the headset's optics.
pub struct Proof {
    _lock: MutexGuard<'static, ()>,
    pub gpu: GpuContext,
    errors: codebrix_hmd_gpu::GpuErrorSubscription,
    optics: StereoOptics,
    /// Eye size at render scale 1.
    pub panel_eye: (u32, u32),
    /// The eye texture (2 layers), its 2D-array view and each layer's view.
    eyes: Option<((u32, u32), wgpu::Texture, wgpu::TextureView, [wgpu::TextureView; 2])>,
    /// The two separate eye textures of two-pass frames (and their views).
    separate: Option<([wgpu::Texture; 2], [wgpu::TextureView; 2])>,
    /// The last frame went to the layered texture (one pass, or the layers setting).
    last_layered: bool,
    /// Two-pass frames render into the layers of one texture (as the headset display's eye
    /// texture) instead of two textures.
    pub eye_layers: bool,
    /// Some((.., timestamp period in ns)) when the device has timestamp queries.
    timer: Option<((), (), (), f64)>,
    /// CPU time of the last frame's recording (`render_eyes`, both eyes), milliseconds.
    pub last_record_ms: f64,
    /// The RGB bytes of the last capture (both eyes side by side).
    pub last_capture: Vec<u8>,
}

/// The proof harness, or None (and SKIPPED printed) when this machine has no Vulkan adapter.
pub fn proof() -> Option<Proof> {
    let lock = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = match GpuContext::open_headless(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::MULTIVIEW) {
        Ok(gpu) => gpu,
        Err(reason) => {
            eprintln!("SKIPPED: no GPU ({reason})");
            return None;
        }
    };
    let profile = codebrix_hmd_profile::testing::odyssey();
    let native = profile.display.native_mode;
    let json = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json")).expect("the headset calibration fixture");
    let calibration = codebrix_hmd_wmr::config::WmrConfig::parse(&json).expect("a valid calibration").to_core(HeadsetIdentity::default());
    let optics = StereoOptics::from_calibration(&calibration).expect("optics from the calibration");
    let timer = gpu.features().contains(wgpu::Features::TIMESTAMP_QUERY).then(|| ((), (), (), f64::from(gpu.queue().get_timestamp_period())));
    eprintln!("GPU: {}", gpu.adapter_name());
    let errors = gpu.subscribe_errors();
    Some(Proof { _lock: lock, gpu, errors, optics, panel_eye: (native.width / 2, native.height), eyes: None, separate: None, last_layered: false, eye_layers: false, timer, last_record_ms: 0.0, last_capture: Vec::new() })
}

/// A head pose in the world: standing at `position` (the eyes' centre), turned `heading` radians
/// to the left of looking along -Z, pitched `pitch` radians up.
pub fn head(position: Vec3, heading: f32, pitch: f32) -> Pose {
    Pose::new(Quat::from_rotation_y(heading) * Quat::from_rotation_x(pitch), position)
}

impl Proof {
    /// Both eyes' cameras for a head pose in the world.
    pub fn cameras(&self, head_world: &Pose) -> [EyeCamera; 2] {
        let poses = self.optics.eye_poses_with_separation(self.optics.eye_separation());
        [0usize, 1].map(|i| {
            let eye = head_world.mul_pose(&poses[i]);
            EyeCamera::new(view_matrix(&eye), self.optics.eyes[i].fov.projection(NEAR_FAR.0, NEAR_FAR.1))
        })
    }

    /// Sets both eyes' hidden-area masks from the headset's optics, as the game does: a 32 x 32
    /// grid, a cell masked when no colour channel of any of its sample points reaches a visible
    /// part of the panel.
    pub fn set_masks(&self, scene: &mut Scene) {
        for (eye, optic) in self.optics.eyes.iter().enumerate() {
            let mask = codebrix_hmd_graphics::hidden_area_mask(32, |uv| {
                let tangent = optic.fov.uv_to_tangent(codebrix_hmd_core::glam::DVec2::new(f64::from(uv.x), f64::from(uv.y)));
                (0..3).any(|channel| optic.tangent_to_panel(channel, tangent).is_some_and(|panel| optic.is_visible(panel)))
            });
            scene.set_eye_mask(eye, &mask);
        }
    }

    /// The eye size at render scale `scale`.
    pub fn eye_size(&self, scale: f32) -> (u32, u32) {
        (((self.panel_eye.0 as f32 * scale).round() as u32).max(8), ((self.panel_eye.1 as f32 * scale).round() as u32).max(8))
    }

    fn ensure_eyes(&mut self, size: (u32, u32)) {
        if self.eyes.as_ref().is_some_and(|e| e.0 == size) {
            return;
        }
        let texture = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("proof eyes"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 2 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let views = [0u32, 1].map(|layer| texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() }));
        self.eyes = Some((size, texture, array, views));
        let separate = [0, 1].map(|_| {
            self.gpu.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("proof eye"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let separate_views = [0, 1].map(|i| separate[i].create_view(&Default::default()));
        self.separate = Some((separate, separate_views));
    }

    /// Records and submits one frame of `scene` at scene time `time` from `head_world`, both
    /// eyes at render scale `scale`, with the two timestamps of `queries` (set, first index)
    /// when given.
    fn submit(&mut self, scene: &mut Scene, time: f64, head_world: &Pose, scale: f32, queries: Option<(&wgpu::QuerySet, u32)>) {
        let size = self.eye_size(scale);
        self.ensure_eyes(size);
        let cameras = self.cameras(head_world);
        scene.prepare(time, &cameras);
        let (_, _, array, views) = self.eyes.as_ref().expect("made above");
        let mut encoder = self.gpu.device().create_command_encoder(&Default::default());
        // The frame's work before the eyes (shadow passes, steps, canvases) comes first, and the
        // time is taken from its start to the end of the last eye pass.
        let writes = queries.map(|(set, first)| wgpu::RenderPassTimestampWrites { query_set: set, beginning_of_pass_write_index: Some(first), end_of_pass_write_index: Some(first + 1) });
        let begun = std::time::Instant::now();
        let layered = scene.multiview_frame() || self.eye_layers || std::env::var("CODEBRIX_HMD_PROOF_EYE_LAYERS").is_ok_and(|v| v == "1");
        if layered {
            scene.render_eyes(&mut encoder, array, [&views[0], &views[1]], size, writes);
        } else {
            let (_, separate) = self.separate.as_ref().expect("made above");
            // Two passes into two textures (render_eyes would draw into the layers).
            let begin = writes.as_ref().map(|t| wgpu::RenderPassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: t.beginning_of_pass_write_index, end_of_pass_write_index: None });
            let end = writes.as_ref().map(|t| wgpu::RenderPassTimestampWrites { query_set: t.query_set, beginning_of_pass_write_index: None, end_of_pass_write_index: t.end_of_pass_write_index });
            let worked = scene.render_shadows(&mut encoder, begin.clone());
            scene.render_eye(&mut encoder, 0, &separate[0], size, if worked { None } else { begin });
            scene.render_eye(&mut encoder, 1, &separate[1], size, end);
        }
        self.last_layered = layered;
        self.last_record_ms = begun.elapsed().as_secs_f64() * 1000.0;
        self.gpu.queue().submit([encoder.finish()]);
        let errors = self.errors.take();
        assert!(errors.is_empty(), "{} GPU error(s), the first: {}", errors.len(), errors.first().map(|e| e.to_string()).unwrap_or_default());
    }

    /// Renders one frame and waits for the GPU.
    pub fn frame(&mut self, scene: &mut Scene, time: f64, head_world: &Pose, scale: f32) {
        self.submit(scene, time, head_world, scale, None);
        self.gpu.wait_idle().expect("GPU");
    }

    /// Renders a frame and writes both eyes side by side as `<name>.png` in the proof folder;
    /// returns its path.
    pub fn capture(&mut self, scene: &mut Scene, time: f64, head_world: &Pose, scale: f32, name: &str) -> PathBuf {
        self.frame(scene, time, head_world, scale);
        let (size, layered_texture, _, _) = self.eyes.as_ref().expect("rendered above");
        let (w, h) = *size;
        let padded = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let mut images = Vec::new();
        for eye in 0..2u32 {
            let (texture, layer) = if self.last_layered { (layered_texture, eye) } else { (&self.separate.as_ref().expect("made with the eyes").0[eye as usize], 0) };
            let buffer = self.gpu.device().create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(padded * h), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut encoder = self.gpu.device().create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer }, aspect: wgpu::TextureAspect::All }, wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
            self.gpu.queue().submit([encoder.finish()]);
            buffer.map_async(wgpu::MapMode::Read, .., |_| {});
            self.gpu.wait_idle().expect("GPU");
            images.push(buffer.get_mapped_range(..).to_vec());
        }
        let mut rgb = Vec::with_capacity((w * 2 * h * 3) as usize);
        for y in 0..h {
            for image in &images {
                let row = &image[(y * padded) as usize..(y * padded + w * 4) as usize];
                for px in row.as_chunks::<4>().0 {
                    rgb.extend_from_slice(&px[..3]);
                }
            }
        }
        let path = proof_dir().join(format!("{name}.png"));
        std::fs::write(&path, png::encode_rgb(w * 2, h, &rgb)).expect("the capture can be written");
        self.last_capture = rgb;
        eprintln!("capture {}", path.display());
        path
    }

    /// The GPU time of both eye passes over `frames` frames at render scale `scale` (after 20
    /// unmeasured frames to settle), the head given by `head_at(frame)`, scene time advancing
    /// 1/90 s a frame from `start`: (mean, median) milliseconds. The frames are submitted back
    /// to back without waiting (the GPU stays busy, as in the headset's frame loop, and its clock
    /// does not drop between frames); every frame has its own two timestamps, read at the end.
    /// Recorded in `costs.tsv` under `feature`. None without timestamps.
    pub fn measure(&mut self, scene: &mut Scene, feature: &str, start: f64, frames: usize, scale: f32, head_at: impl Fn(usize) -> Pose) -> Option<(f64, f64)> {
        self.measure_with(scene, feature, start, frames, scale, head_at, |_, _| {})
    }

    /// [`Proof::measure`] with `before(scene, frame)` called before each frame (settling frames
    /// included) - for costs of something the application changes every frame.
    #[allow(clippy::too_many_arguments)]
    pub fn measure_with(&mut self, scene: &mut Scene, feature: &str, start: f64, frames: usize, scale: f32, head_at: impl Fn(usize) -> Pose, mut before: impl FnMut(&mut Scene, usize)) -> Option<(f64, f64)> {
        let period = self.timer.as_ref()?.3;
        for i in 0..20 {
            before(scene, i);
            self.submit(scene, start + i as f64 / 90.0, &head_at(0), scale, None);
        }
        let device = self.gpu.device().clone();
        let count = (frames * 2) as u32;
        let set = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("proof timestamps"), ty: wgpu::QueryType::Timestamp, count });
        let (mut cpu_prepare, mut cpu_record) = (0.0f64, 0.0f64);
        for i in 0..frames {
            before(scene, 20 + i);
            self.submit(scene, start + (20 + i) as f64 / 90.0, &head_at(i), scale, Some((&set, (i * 2) as u32)));
            cpu_prepare += scene.stats().cpu_prepare_ms;
            cpu_record += self.last_record_ms;
            if i % 3 == 2 {
                // At most a few frames in flight, as the frame loop keeps it.
                let _ = device.poll(wgpu::PollType::Poll);
            }
        }
        let bytes = u64::from(count) * 8;
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let readback = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&set, 0..count, &resolve, 0);
        encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, Some(bytes));
        self.gpu.queue().submit([encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |_| {});
        self.gpu.wait_idle().ok()?;
        let t: Vec<u64> = readback.get_mapped_range(..).as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
        let mut times: Vec<f64> = t.chunks(2).filter(|p| p[0] != 0 && p[1] > p[0]).map(|p| (p[1] - p[0]) as f64 * period / 1e6).collect();
        if times.is_empty() {
            return None;
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let median = times[times.len() / 2];
        let size = self.eye_size(scale);
        let stats = scene.stats();
        let (cpu_prepare, cpu_record) = (cpu_prepare / frames as f64, cpu_record / frames as f64);
        let line = format!("{feature}\t{}x{} per eye\t{} frames\tmean {mean:.3} ms\tmedian {median:.3} ms\tdraws/eye {}\ttriangles/eye {}\tcpu prepare {cpu_prepare:.3} ms\tcpu record {cpu_record:.3} ms\n", size.0, size.1, times.len(), stats.draw_calls_per_eye, stats.triangles_per_eye);
        eprint!("COST {line}");
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(proof_dir().join("costs.tsv")).expect("costs.tsv");
        let _ = file.write_all(line.as_bytes());
        Some((mean, median))
    }
}

/// A world transform: translation, rotation about +Y, and scale.
pub fn placed(position: Vec3, yaw: f32, scale: Vec3) -> Mat4 {
    Mat4::from_scale_rotation_translation(scale, Quat::from_rotation_y(yaw), position)
}

/// The mean RGB of a rectangle of a capture (for checks that something was drawn where
/// expected): `rgb` is the side-by-side image `width` wide.
pub fn mean_rgb(rgb: &[u8], width: u32, x0: u32, y0: u32, w: u32, h: u32) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let i = ((y * width + x) * 3) as usize;
            for c in 0..3 {
                sum[c] += f64::from(rgb[i + c]);
            }
        }
    }
    let n = f64::from(w * h);
    [(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32]
}
