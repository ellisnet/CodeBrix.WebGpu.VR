//! The renderer core (INTERNAL): our own 2D renderer for wgpu on kurbo - stencil-then-cover
//! with 4x MSAA, non-zero and even-odd fills, strokes with caps, joins, miter limit and dashes,
//! solid colours, linear / radial / sweep gradients with pad / repeat / reflect, images,
//! opacity, clips, groups with every mix and compose mode; stroke sets in one instanced draw each
//! (strokes.wgsl), their colours picked from a live picture; a layer's surface finish (a height
//! pass and the lit composite); drawing into a picture target instead of the output view; a stroke
//! set's checkpoint cache (saved multisampled states restored by a texture copy) and stroke-level
//! transitions (two record buffers per draw); a layer's water - refraction and reflection - in its
//! effect group's composite, ripple fields evaluated per pixel; internal targets sized to the
//! frame's drawing instead of the whole output, opted in (target_window.rs). The consumer-facing API is NoSkia's
//! (the session and its shapes) and [`VectorScene`](crate::rendering::VectorScene).

mod build;
pub(crate) mod filter_runner;
pub(crate) mod coverage_blend;
mod glyph_gpu;
pub(crate) mod glyph_notes;
pub(crate) mod glyph_pages;
mod gpu;
mod gpu_timer;
mod paint;
mod target_window;
mod texture_ledger;
#[cfg(test)]
mod tests_checkpoints;
#[cfg(test)]
mod tests_coverage_review;
#[cfg(test)]
mod tests_coverage_text;
#[cfg(test)]
mod tests_gpu_half;
#[cfg(test)]
mod tests_ownership_upload;
#[cfg(test)]
mod tests_strokes;
#[cfg(test)]
mod tests_target_window;

pub use build::RenderStats;
pub(crate) use build::FxPassData;
#[cfg(test)]
pub(crate) use build::Builder as TestBuilder;
#[cfg(test)]
pub(crate) use build::StrokeSource as TestStrokeSource;
#[cfg(test)]
pub(crate) use build::{CompositeMode as TestCompositeMode, Op as TestOp, WaterBinding as TestWaterBinding};
pub(crate) use paint::srgb_to_linear;

use codebrix_hmd_gpu::{wgpu, GpuContext};

use crate::rendering::cpu_clock;
use crate::rendering::picture_target::PictureTarget;
use crate::rendering::vector_scene::VectorScene;

/// The colour format the renderer's last pass writes (the format of the views it is handed):
/// what its pipelines are made for. The browser version also carried the page canvas's storage
/// format and compositing mode; a texture has neither - the renderer always writes linear colour
/// premultiplied by alpha, through the view's encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RenderTarget {
    /// The format of the views drawn into.
    pub(crate) format: wgpu::TextureFormat,
}

/// What one draw of the renderer records into, and all it needs of a frame: the context (device
/// and queue), the encoder, the view to draw over and its size in pixels (a texture of the
/// application's: [`OffscreenRenderer`](crate::rendering::OffscreenRenderer)).
pub(crate) struct FrameOutput<'a> {
    /// The device and queue.
    pub(crate) context: &'a GpuContext,
    /// The encoder the passes are recorded into.
    pub(crate) encoder: &'a mut wgpu::CommandEncoder,
    /// The view drawn over (loaded, never cleared), in the format the renderer was prepared for.
    pub(crate) view: &'a wgpu::TextureView,
    /// The view's width in device pixels.
    pub(crate) width: u32,
    /// The view's height in device pixels.
    pub(crate) height: u32,
}

/// The renderer: the CPU builder and the GPU state.
#[derive(Default)]
pub(crate) struct VectorRenderer {
    builder: build::Builder,
    gpu: Option<gpu::Gpu>,
    target: Option<RenderTarget>,
    /// The application's text backdrop (None: Unknown).
    backdrop: Option<crate::rendering::TextBackdrop>,
    /// The renderers of a scene's pre-renders (pattern tiles, filter sources and pictures), one
    /// per picture size, so neither the main frame's internal targets nor theirs are made again
    /// for pictures of other sizes; a size not drawn in a frame lets its renderer go.
    aux: std::collections::HashMap<(u32, u32), Box<VectorRenderer>>,
    /// The SVG filter passes (their pipelines and value textures; made at the first filter).
    filters: Option<filter_runner::FilterRunner>,
}

impl VectorRenderer {
    /// Makes the pipelines for this target (again when the target changes).
    pub(crate) fn prepare(&mut self, context: &GpuContext, target: &RenderTarget) {
        if self.target != Some(*target) || self.gpu.is_none() {
            self.gpu = Some(gpu::Gpu::new(context.device(), target));
            self.target = Some(*target);
            self.builder.ramps.clear();
        }
    }

    /// Draws the scene over the output - or, for a picture target, into the picture (at its
    /// size, cleared first). The text backdrop is the application's, else Unknown.
    pub(crate) fn render_output(&mut self, frame: &mut FrameOutput<'_>, scene: &VectorScene, picture: Option<&PictureTarget>) -> RenderStats {
        let backdrop = self.backdrop.unwrap_or_default();
        self.render_with_backdrop(frame, scene, picture, backdrop)
    }

    /// Sets the application's text backdrop (None: Unknown).
    pub(crate) fn set_backdrop(&mut self, backdrop: Option<crate::rendering::TextBackdrop>) {
        self.backdrop = backdrop;
    }

    fn render_with_backdrop(&mut self, frame: &mut FrameOutput<'_>, scene: &VectorScene, picture: Option<&PictureTarget>, backdrop: crate::rendering::TextBackdrop) -> RenderStats {
        if !scene.pre_renders.is_empty() {
            self.pre_render(frame, scene, backdrop);
        } else if !self.aux.is_empty() {
            self.aux.clear();
        }
        self.builder.backdrop = backdrop;
        let Some(gpu) = self.gpu.as_mut() else {
            return RenderStats::default();
        };
        let start = cpu_clock::now_ms();
        let (width, height) = picture.map_or((frame.width, frame.height), |p| p.size());
        self.builder.build(scene, width, height);
        let built = cpu_clock::now_ms();
        let (draw_calls, passes) = gpu.encode(frame, &mut self.builder, picture);
        let mut stats = self.builder.stats;
        stats.draw_calls = draw_calls;
        stats.passes = passes;
        stats.build_ms = (built - start).max(0.0);
        stats.encode_ms = cpu_clock::since_ms(built);
        stats
    }

    /// Does a scene's pre-renders, in order, into the frame's encoder (crate-internal): each
    /// picture drawn by the auxiliary renderer (its own pre-renders first), each filter run.
    fn pre_render(&mut self, frame: &mut FrameOutput<'_>, scene: &VectorScene, backdrop: crate::rendering::TextBackdrop) {
        let Some(target) = self.target else { return };
        let mut used: Vec<(u32, u32)> = Vec::new();
        for pre in &scene.pre_renders {
            match pre {
                crate::rendering::PreRender::Picture { target: picture, scene: sub } => {
                    used.push(picture.size());
                    let aux = self.aux.entry(picture.size()).or_default();
                    aux.prepare(frame.context, &target);
                    aux.backdrop = self.backdrop;
                    picture.mark_drawn(crate::rendering::picture_target::canvas_frame());
                    let view = picture.texture(frame.context.device()).view;
                    let (width, height) = picture.size();
                    let mut output = FrameOutput { context: frame.context, encoder: frame.encoder, view: &view, width, height };
                    aux.render_with_backdrop(&mut output, sub, Some(picture), backdrop);
                }
                crate::rendering::PreRender::Filter(job) => {
                    let runner = self.filters.get_or_insert_with(|| filter_runner::FilterRunner::new(frame.context.device()));
                    runner.run(frame.context, frame.encoder, job);
                }
            }
        }
        self.aux.retain(|size, _| used.contains(size));
    }

    /// Sets the geometry cache's byte budget (build.rs `CACHE_BUDGET_BYTES` by default); the
    /// next frame keeps to it.
    pub(crate) fn set_cache_budget(&mut self, bytes: usize) {
        self.builder.set_cache_budget(bytes);
    }

    /// The geometry cache's byte budget.
    pub(crate) fn cache_budget(&self) -> usize {
        self.builder.cache_budget()
    }

    /// Internal targets sized to the frame's drawing (true, opt-in) or to the whole texture (false, the
    /// default; target_window.rs; Not in C#).
    pub(crate) fn set_content_sized_targets(&mut self, on: bool) {
        self.builder.set_content_sized_targets(on);
    }

    /// True while the internal targets are sized to the drawing (off by default).
    pub(crate) fn content_sized_targets(&self) -> bool {
        self.builder.content_sized_targets()
    }

    /// The GPU timing of the renderer's work (gpu_timer.rs; Not in C#), once prepared.
    pub(crate) fn timing(&mut self) -> Option<&mut gpu_timer::GpuTiming> {
        self.gpu.as_mut().map(|gpu| &mut gpu.timing)
    }
}
