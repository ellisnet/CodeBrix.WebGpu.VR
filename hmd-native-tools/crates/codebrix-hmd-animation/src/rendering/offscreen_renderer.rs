//! `OffscreenRenderer` (Not in C#): THE renderer of this crate. It draws a [`VectorScene`] (a
//! [`DrawingSession`](crate::DrawingSession) records itself into one) into a texture view of a
//! chosen size on the caller's command encoder - in a headset, a panel's picture, rendered ONCE
//! per frame (mono) and then shown on the panel in both eyes. (The browser version also drew as a
//! layer of a page's canvas; that host is not here.)
//!
//! THE CONVENTION: the renderer writes LINEAR colour, PREMULTIPLIED by its alpha, over what the
//! view holds (it LOADS the view and never clears it), so the caller clears the view first - to
//! transparent, or to a colour - in a pass of its own on the same encoder. With an sRGB format
//! (`Rgba8UnormSrgb`, the panel textures' format) the view encodes on write, so the texture holds
//! sRGB-encoded PREMULTIPLIED colour: show it with premultiplied-alpha blending (`One,
//! OneMinusSrcAlpha`). With a linear format (`Rgba16Float`) the texture holds the linear values.
//! Pixel space: x to the right, y DOWN, (0, 0) the top-left corner of the texture, one unit a
//! texel.
//!
//! A [`PictureTarget`](crate::rendering::PictureTarget) is drawn with
//! [`OffscreenRenderer::render_picture`]; drawings rendered after it in the same encoder that read
//! it see this frame's picture. Number the frames with [`OffscreenRenderer::begin_frame`] to have
//! a read made before the picture was drawn reported.
//!
//! GPU TIMING ([`OffscreenRenderer::set_gpu_timing`], off by default): the renderer does not see
//! the caller submit its encoder, so the caller says so with
//! [`OffscreenRenderer::encoder_submitted`] after `queue.submit`; only then are the results of the
//! renders recorded into that encoder mapped (mapping earlier would be an error at the submit).
//! A map finishes only when the device is polled: call `context.device().poll(..)` (or
//! [`GpuContext::wait_idle`]) after `encoder_submitted`, then read
//! [`OffscreenRenderer::gpu_ms`]. Without `encoder_submitted` the results are never mapped: after a
//! few renders every read-back buffer is waiting and nothing more is timed (`gpu_ms` stays None;
//! never an error).

use codebrix_hmd_gpu::{wgpu, GpuContext};

use crate::rendering::core::{FrameOutput, RenderStats, RenderTarget, VectorRenderer};
use crate::rendering::picture_target::{self, PictureTarget};
use crate::rendering::vector_scene::VectorScene;

/// The renderer drawing into the application's own textures (Not in C#; see the module's text).
/// Keep one for many draws: it holds its pipelines, its buffers and the pictures it has uploaded,
/// from frame to frame.
pub struct OffscreenRenderer {
    renderer: VectorRenderer,
    format: wgpu::TextureFormat,
    gpu_timing: bool,
    gpu_timing_supported: bool,
    text_backdrop: crate::rendering::TextBackdrop,
}

impl OffscreenRenderer {
    /// A renderer on `context`'s device whose pipelines draw into views of `format` (the format
    /// of every view handed to [`OffscreenRenderer::render`]; the view's texture needs
    /// `RENDER_ATTACHMENT`).
    pub fn new(context: &GpuContext, format: wgpu::TextureFormat) -> OffscreenRenderer {
        let mut renderer = VectorRenderer::default();
        renderer.prepare(context, &RenderTarget { format });
        let mut gpu_timing_supported = false;
        if let Some(timing) = renderer.timing() {
            // Mapped when the application says it submitted, never at the next render.
            timing.set_map_on_next_frame(false);
            gpu_timing_supported = timing.supported();
        }
        OffscreenRenderer { renderer, format, gpu_timing: false, gpu_timing_supported, text_backdrop: crate::rendering::TextBackdrop::Unknown }
    }

    /// The format of the views it draws into.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Says what lies under the drawing in the application's texture where the drawing leaves it
    /// transparent (Not in C#; default [`TextBackdrop::Unknown`](crate::rendering::TextBackdrop::Unknown)),
    /// for coverage text's edges: the colour the texture was cleared to
    /// ([`TextBackdrop::Color`](crate::rendering::TextBackdrop::Color)) makes coverage text there
    /// exactly a browser's blend over it. From the next render on; nothing else changes.
    pub fn set_text_backdrop(&mut self, backdrop: crate::rendering::TextBackdrop) {
        self.text_backdrop = backdrop;
        self.renderer.set_backdrop(Some(backdrop));
    }

    /// The text backdrop (Unknown unless set).
    pub fn text_backdrop(&self) -> crate::rendering::TextBackdrop {
        self.text_backdrop
    }

    /// Numbers the frame being rendered (Not in C#): a drawing rendered in frame `number` that
    /// reads a [`PictureTarget`] not yet drawn in that frame reports it (through its session's
    /// reports). 0 (the default) turns the check off. Call it once per frame, before the frame's
    /// renders.
    pub fn begin_frame(&mut self, number: u64) {
        picture_target::set_canvas_frame(number);
    }

    /// Records the drawing of `scene` over `view` (`width` x `height` pixels: the size of the
    /// view's texture) into `encoder`, on `context` (the context the renderer was made with),
    /// and returns the frame's counters and CPU timings (`record_ms` stays 0: recording the scene
    /// is the caller's). Nothing is submitted: submit the encoder, then read or sample the
    /// texture.
    pub fn render(&mut self, context: &GpuContext, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, width: u32, height: u32, scene: &VectorScene) -> RenderStats {
        let mut output = FrameOutput { context, encoder, view, width, height };
        self.renderer.render_output(&mut output, scene, None)
    }

    /// Records the drawing of `scene` INTO `target` (cleared to transparent first, at the
    /// target's own size; the scene is calibrated to that size) and marks the picture drawn in the
    /// current frame ([`OffscreenRenderer::begin_frame`]). Drawings rendered after this in the same
    /// encoder that read the picture (a stroke set's colour source, an image of the target) see
    /// this frame's picture. The renderer's format does not matter for this: a picture is always
    /// `Rgba8Unorm` holding premultiplied sRGB-encoded colour.
    pub fn render_picture(&mut self, context: &GpuContext, encoder: &mut wgpu::CommandEncoder, target: &PictureTarget, scene: &VectorScene) -> RenderStats {
        target.mark_drawn(picture_target::canvas_frame());
        let view = target.texture(context.device()).view;
        let (width, height) = target.size();
        let mut output = FrameOutput { context, encoder, view: &view, width, height };
        self.renderer.render_output(&mut output, scene, Some(target))
    }

    /// Switches the GPU TIMING of the renders on or off (Not in C#; off by default): while on, each
    /// render's [`RenderStats::gpu_ms`] and [`OffscreenRenderer::gpu_ms`] hold the GPU
    /// milliseconds of the latest render whose result has come back (see the module's text: call
    /// [`OffscreenRenderer::encoder_submitted`] after each submit). Needs the device feature
    /// `TIMESTAMP_QUERY` (see [`OffscreenRenderer::gpu_timing_supported`]); without it the timing
    /// is a quiet no-op. Off, the renders record their passes exactly as without timing.
    pub fn set_gpu_timing(&mut self, on: bool) {
        self.gpu_timing = on;
        if let Some(timing) = self.renderer.timing() {
            timing.set_enabled(on);
        }
    }

    /// True while the GPU timing is switched on (asked for, whether or not the device can).
    pub fn gpu_timing(&self) -> bool {
        self.gpu_timing
    }

    /// True when the renderer's device can time its work (it has `TIMESTAMP_QUERY`).
    pub fn gpu_timing_supported(&self) -> bool {
        self.gpu_timing_supported
    }

    /// Sets the byte budget of the renderer's GEOMETRY CACHE (Not in C#; default 32 MiB,
    /// 33,554,432 bytes), from the next render on. The cache keeps the flattened outlines and
    /// stroked fans of the shapes drawn (8 bytes a point, and about 100 bytes a fan), so that a
    /// shape that moves, turns or scales a little - or comes back after being hidden - is not
    /// flattened again. Above the budget the fans used least recently are dropped, down to three
    /// quarters of it, never one the frame just drew. A SMALLER budget holds less memory but
    /// flattens again what it dropped; a LARGER one keeps more of a long, varied drawing ready.
    /// Nothing drawn changes. (One renderer serves every drawing of a session, so the budget is
    /// shared by them.)
    pub fn set_geometry_cache_budget(&mut self, bytes: usize) {
        self.renderer.set_cache_budget(bytes);
    }

    /// The geometry cache's byte budget (32 MiB unless set).
    pub fn geometry_cache_budget(&self) -> usize {
        self.renderer.cache_budget()
    }

    /// OPT-IN (Not in C#; off by default): sizes the renderer's INTERNAL TARGETS to the drawing
    /// (true) instead of the view (false, the default), from the next render on. The targets are
    /// the renderer's own: a 4-sample colour target and stencil per nesting level of groups (20
    /// bytes a pixel each), the mix modes' backdrop copy, the effect textures, a finished layer's
    /// height record and the stroke checkpoints. Use it for a small drawing on a large texture:
    /// memory and fill work then go in proportion to the drawing (its box grown by its effects'
    /// reach, rounded out to 16 pixels with a little slack); the targets follow the drawing, are
    /// made again only when its size needs it (at least half as large again) and smaller once it
    /// used a quarter of them or less for 120 frames in a row. Pixels on stroke-set edges and
    /// filtered water samples can differ slightly (float rounding) from the view-sized rendering;
    /// a checkpointed painting is drawn whole once more when the targets move. The view is drawn
    /// over at the same places either way.
    pub fn set_content_sized_targets(&mut self, on: bool) {
        self.renderer.set_content_sized_targets(on);
    }

    /// True while the internal targets are sized to the drawing (false by default).
    pub fn content_sized_targets(&self) -> bool {
        self.renderer.content_sized_targets()
    }

    /// Says that the encoder of the renders recorded so far has been SUBMITTED (call it right after
    /// `queue.submit`): their timing results are mapped now, to be read a little later (natively:
    /// after the device is polled). Nothing happens while the timing is off and nothing waits.
    pub fn encoder_submitted(&mut self) {
        if let Some(timing) = self.renderer.timing() {
            timing.collect();
            timing.submitted();
        }
    }

    /// The GPU milliseconds of the latest timed render whose result has come back (taking the
    /// results that have arrived first); None while the timing is off, where the device lacks
    /// `TIMESTAMP_QUERY`, and before the first result.
    pub fn gpu_ms(&mut self) -> Option<f64> {
        let timing = self.renderer.timing()?;
        timing.collect();
        timing.latest_ms()
    }
}
