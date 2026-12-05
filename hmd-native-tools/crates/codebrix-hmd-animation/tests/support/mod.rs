//! The offscreen proof harness of this crate's GPU tests: the real wgpu path on the machine's
//! Vulkan adapter (a headless device, as the VR runtime's offscreen mode opens one), drawings
//! rendered by [`OffscreenRenderer`] into an `Rgba8UnormSrgb` texture - the format of a panel's
//! picture - and read back.
//!
//! - The texture is cleared to `clear` (linear, premultiplied) before each render; read back, its
//!   pixels are turned into STRAIGHT-alpha sRGB RGBA (the texture holds premultiplied
//!   sRGB-encoded colour: decoded, divided by alpha, encoded again).
//! - Images go to `$CODEBRIX_HMD_CAPTURES/animation-proofs/` when that is set, else to
//!   `codebrix-hmd-animation-proofs/` in the system's temporary folder; never into the
//!   repository. Costs are appended to `costs.tsv` there.
//! - GPU time of one redraw is the renderer's own timestamp pair (its first pass's beginning to
//!   its last pass's end), frames submitted and waited for one at a time; the median of the
//!   frames timed is reported.
//! - Without a GPU every proof prints SKIPPED and passes. GPU proofs take one lock, so they never
//!   run at the same time (timings would disturb each other).

#![allow(dead_code)]

pub mod png;

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use codebrix_hmd_animation::rendering::{OffscreenRenderer, VectorScene};
use codebrix_hmd_animation::text::FontRegistry;
use codebrix_hmd_gpu::{GpuContext, wgpu};

/// The format of the proofs' textures: a panel picture's.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

static GPU_LOCK: Mutex<()> = Mutex::new(());

/// The folder proofs write to.
pub fn proof_dir() -> PathBuf {
    let dir = match std::env::var("CODEBRIX_HMD_CAPTURES") {
        Ok(d) if !d.is_empty() => PathBuf::from(d).join("animation-proofs"),
        _ => std::env::temp_dir().join("codebrix-hmd-animation-proofs"),
    };
    std::fs::create_dir_all(&dir).expect("the proof folder can be made");
    dir
}

/// The repository's test assets folder.
pub fn test_assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets")
}

/// The crate's own test fixtures (the SVG documents, Lottie files and caption text of the
/// browser crate's demo scenes, which were written for that sample).
pub fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).expect("a test fixture")
}

/// The Doto font of the repository's test assets (always there).
pub fn doto_bytes() -> Vec<u8> {
    std::fs::read(test_assets().join("fonts/Doto/static/Doto-Regular.ttf")).expect("the Doto test font")
}

/// The fonts the demo scenes draw with: Roboto and Open Sans (as in the browser sample) from the
/// folder `CODEBRIX_HMD_ANIMATION_TEST_FONTS` names, else from the repository's test assets
/// (tests/assets/fonts: `Roboto/Roboto-Regular.ttf` and `OpenSans/OpenSans-Regular.ttf`, each with
/// its OFL.txt beside it); without them Doto (the repository's other test font; the scenes then
/// look different, every glyph a grid of dots). Returns the registry and the bytes registered.
pub fn demo_fonts() -> (FontRegistry, Vec<Vec<u8>>, &'static str) {
    let fonts = FontRegistry::new();
    let mut bytes = Vec::new();
    let dir = match std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => test_assets().join("fonts"),
    };
    {
        if let (Ok(r), Ok(o)) = (std::fs::read(dir.join("Roboto/Roboto-Regular.ttf")), std::fs::read(dir.join("OpenSans/OpenSans-Regular.ttf"))) {
            fonts.register_font(r.clone(), None).unwrap();
            fonts.register_font(o.clone(), None).unwrap();
            return (fonts, vec![r, o], "Roboto + Open Sans");
        }
    }
    // Doto also answers to the two family names some scenes ask for by name (the
    // missing-characters scene compares the two fonts' .notdef glyphs).
    let d = doto_bytes();
    fonts.register_font(d.clone(), None).unwrap();
    fonts.register_font(d.clone(), Some("Roboto")).unwrap();
    fonts.register_font(d.clone(), Some("Open Sans")).unwrap();
    bytes.push(d);
    (fonts, bytes, "Doto (also under the names Roboto and Open Sans)")
}

/// A GPU proof: the device and its renderer.
pub struct Proof {
    _lock: MutexGuard<'static, ()>,
    pub gpu: GpuContext,
    errors: codebrix_hmd_gpu::GpuErrorSubscription,
    pub renderer: OffscreenRenderer,
    target: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
}

/// The proof harness, or None (and SKIPPED printed) when this machine has no Vulkan adapter.
pub fn proof() -> Option<Proof> {
    let lock = GPU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = match GpuContext::open_headless(wgpu::Features::TIMESTAMP_QUERY) {
        Ok(gpu) => gpu,
        Err(reason) => {
            eprintln!("SKIPPED: no GPU ({reason})");
            return None;
        }
    };
    eprintln!("GPU: {}", gpu.adapter_name());
    let errors = gpu.subscribe_errors();
    let renderer = OffscreenRenderer::new(&gpu, FORMAT);
    Some(Proof { _lock: lock, gpu, errors, renderer, target: None })
}

impl Proof {
    fn ensure_target(&mut self, width: u32, height: u32) {
        if self.target.as_ref().is_some_and(|t| t.0 == width && t.1 == height) {
            return;
        }
        let texture = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("animation proof target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.target = Some((width, height, texture, view));
    }

    /// The texture the last render drew into, and its view (for a caller that renders itself).
    pub fn target(&mut self, width: u32, height: u32) -> (&wgpu::Texture, &wgpu::TextureView) {
        self.ensure_target(width, height);
        let t = self.target.as_ref().unwrap();
        (&t.2, &t.3)
    }

    /// Records the clear of the target to `clear` (linear premultiplied RGBA).
    pub fn clear(&mut self, encoder: &mut wgpu::CommandEncoder, width: u32, height: u32, clear: [f64; 4]) {
        self.ensure_target(width, height);
        let view = &self.target.as_ref().unwrap().3;
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("animation proof clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: clear[0], g: clear[1], b: clear[2], a: clear[3] }), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    /// Clears the target, renders `scene` over it, submits, waits, and returns the GPU
    /// milliseconds of the render when timing is on.
    pub fn render(&mut self, scene: &VectorScene, width: u32, height: u32, clear: [f64; 4]) -> Option<f64> {
        let mut encoder = self.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("animation proof") });
        self.clear(&mut encoder, width, height, clear);
        let view = self.target.as_ref().unwrap().3.clone();
        self.renderer.render(&self.gpu, &mut encoder, &view, width, height, scene);
        self.gpu.queue().submit([encoder.finish()]);
        self.renderer.encoder_submitted();
        self.gpu.wait_idle().unwrap();
        self.check_errors();
        self.renderer.gpu_ms()
    }

    /// Panics on any uncaptured GPU error since the last check.
    pub fn check_errors(&mut self) {
        let errors = self.errors.take();
        assert!(errors.is_empty(), "GPU errors: {errors:?}");
    }

    /// The target's pixels as STRAIGHT-alpha sRGB RGBA rows.
    pub fn read(&mut self) -> Vec<u8> {
        let (width, height, texture, _) = self.target.as_ref().unwrap();
        let (width, height) = (*width, *height);
        let padded = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.gpu.device().create_buffer(&wgpu::BufferDescriptor { label: Some("animation proof readback"), size: u64::from(padded * height), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let mut encoder = self.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("animation proof readback") });
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) } }, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
        self.gpu.queue().submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("the readback maps"));
        self.gpu.wait_idle().unwrap();
        let view = buffer.slice(..).get_mapped_range();
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            for px in view[row * padded as usize..row * padded as usize + width as usize * 4].chunks_exact(4) {
                out.extend_from_slice(&unpremultiply(px));
            }
        }
        drop(view);
        buffer.unmap();
        out
    }

    /// Renders and reads back (straight RGBA).
    pub fn capture(&mut self, scene: &VectorScene, width: u32, height: u32, clear: [f64; 4]) -> Vec<u8> {
        self.render(scene, width, height, clear);
        self.read()
    }

    /// The median GPU milliseconds of redrawing `scene` at `width` x `height`, over `frames`
    /// renders SUBMITTED BACK TO BACK (as a session's frames are: waiting for the GPU after each
    /// one lets this laptop's integrated GPU lower its clock and inflates every number), after two
    /// unmeasured renders that make the pipelines, targets and caches. Each render's own
    /// timestamps (first pass to last pass) are read as their results come back.
    pub fn time(&mut self, scene: &VectorScene, width: u32, height: u32, frames: usize) -> f64 {
        for _ in 0..2 {
            self.render(scene, width, height, [0.0; 4]);
        }
        self.renderer.set_gpu_timing(true);
        let view = self.target(width, height).1.clone();
        let mut samples = Vec::new();
        let mut last = None;
        for _ in 0..frames {
            let mut encoder = self.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("animation proof timing") });
            self.clear(&mut encoder, width, height, [0.0; 4]);
            self.renderer.render(&self.gpu, &mut encoder, &view, width, height, scene);
            self.gpu.queue().submit([encoder.finish()]);
            self.renderer.encoder_submitted();
            let _ = self.gpu.device().poll(wgpu::PollType::Poll);
            take_new(&mut self.renderer, &mut last, &mut samples);
        }
        self.gpu.wait_idle().unwrap();
        take_new(&mut self.renderer, &mut last, &mut samples);
        self.renderer.set_gpu_timing(false);
        self.check_errors();
        median(samples)
    }
}

/// Takes the renderer's latest GPU time when a new result arrived.
pub fn take_new(renderer: &mut OffscreenRenderer, last: &mut Option<f64>, samples: &mut Vec<f64>) {
    if let Some(ms) = renderer.gpu_ms()
        && Some(ms) != *last
    {
        samples.push(ms);
        *last = Some(ms);
    }
}

/// The median (NaN for none).
pub fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples.get(samples.len() / 2).copied().unwrap_or(f64::NAN)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// A texel of the target (premultiplied, sRGB-encoded) as straight-alpha sRGB RGBA.
pub fn unpremultiply(px: &[u8]) -> [u8; 4] {
    let a = f32::from(px[3]) / 255.0;
    let un = |c: u8| if a > 0.0 { (linear_to_srgb((srgb_to_linear(f32::from(c) / 255.0) / a).min(1.0)) * 255.0).round() as u8 } else { 0 };
    [un(px[0]), un(px[1]), un(px[2]), px[3]]
}

/// Straight RGBA composited over an opaque sRGB colour in linear light (what a panel over that
/// colour shows), alpha 255.
pub fn over(rgba: &[u8], background: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let a = f32::from(px[3]) / 255.0;
        for c in 0..3 {
            let v = srgb_to_linear(f32::from(px[c]) / 255.0) * a + srgb_to_linear(f32::from(background[c]) / 255.0) * (1.0 - a);
            out.push((linear_to_srgb(v) * 255.0).round() as u8);
        }
        out.push(255);
    }
    out
}

/// Writes a PNG into the proof folder and returns its path.
pub fn write_png(name: &str, width: u32, height: u32, rgba: &[u8]) -> PathBuf {
    let path = proof_dir().join(name);
    std::fs::write(&path, png::encode_rgba(width, height, rgba)).expect("the PNG can be written");
    path
}

/// Appends a cost line (`drawing`, size, GPU ms, note) to costs.tsv in the proof folder.
pub fn append_cost(drawing: &str, width: u32, height: u32, ms: f64, note: &str) {
    use std::io::Write;
    let path = proof_dir().join("costs.tsv");
    let new = !path.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap();
    if new {
        writeln!(f, "drawing\twidth\theight\tgpu_ms_per_redraw\tnote").unwrap();
    }
    writeln!(f, "{drawing}\t{width}\t{height}\t{ms:.3}\t{note}").unwrap();
    eprintln!("COST {drawing} {width}x{height}: {ms:.3} ms ({note})");
}

/// Several pictures of one size side by side in a grid of `columns` (for looking at many
/// captures at once), each downscaled by `shrink` (box filter), on an opaque background.
pub fn contact_sheet(pictures: &[(u32, u32, Vec<u8>)], columns: usize, shrink: u32) -> (u32, u32, Vec<u8>) {
    let (w, h) = (pictures[0].0 / shrink, pictures[0].1 / shrink);
    let rows = pictures.len().div_ceil(columns);
    let (sw, sh) = (w * columns as u32 + (columns as u32 + 1) * 4, h * rows as u32 + (rows as u32 + 1) * 4);
    let mut sheet = vec![60u8; (sw * sh * 4) as usize];
    for px in sheet.chunks_exact_mut(4) {
        px[3] = 255;
    }
    for (i, (pw, _, rgba)) in pictures.iter().enumerate() {
        let (cx, cy) = (4 + (i % columns) as u32 * (w + 4), 4 + (i / columns) as u32 * (h + 4));
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0u32; 4];
                for dy in 0..shrink {
                    for dx in 0..shrink {
                        let k = (((y * shrink + dy) * pw + x * shrink + dx) * 4) as usize;
                        for c in 0..4 {
                            acc[c] += u32::from(rgba[k + c]);
                        }
                    }
                }
                let k = (((cy + y) * sw + cx + x) * 4) as usize;
                for c in 0..4 {
                    sheet[k + c] = (acc[c] / (shrink * shrink)) as u8;
                }
            }
        }
    }
    (sw, sh, sheet)
}
