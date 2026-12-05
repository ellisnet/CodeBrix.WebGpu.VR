//! [`Drawing`]: the RETAINED 2D drawing a VR session shows on a panel - made from a
//! [`DrawingDescription`], replaced whole on each commit, with a clock advanced natively, rendered
//! into a texture of the panel's size ONLY when its description or its time changed.
//!
//! THE CLOCK ([`DrawingTime`]): either FIXED at a time the application sets (C#'s
//! `DrawingSession.Time` with no playback controller: each change a command), or a
//! [`PlaybackController`] (C#'s `session.Playback`) whose play, pause, seek, speed, loop and step
//! are commands and which the session advances by the scene time's step every frame
//! ([`Drawing::advance`]; the controller caps one step at its `max_step`, so a hitch does not jump
//! the animation). A replacement of the description keeps the clock.
//!
//! WHAT A FRAME COSTS: [`Drawing::render`] records nothing when the drawing's description, its
//! time and the texture's size are what they were at the last render - a still drawing, or a
//! paused one, costs nothing per frame. Otherwise it clears the texture to transparent and draws
//! the whole drawing (the renderer's geometry cache keeps flattened outlines between frames, so a
//! drawing that only moves is not flattened again).
//!
//! CUES: the timeline's cues entered and left, and the end of a non-looping playback, are
//! reported as [`DrawingEvent`]s (C#'s `DrawingCue` events), in time order within a frame.

use codebrix_hmd_gpu::{GpuContext, wgpu};

use crate::animation::PlaybackController;
use crate::drawing_session::DrawingSession;
use crate::geometry::RectangleF;
use crate::mask_meaning::MaskMeaning;
use crate::models::ElementId;
use crate::painting::DrawingOwnershipMap;
use crate::rendering::{OffscreenRenderer, RenderStats, VectorScene};
use crate::safe_areas::{SafeAreaCheckOptions, SafeAreaFinding, SafeAreaGuide};
use crate::shapes::DrawingShape;
use crate::text::FontRegistry;
use crate::vr::build::{Built, build};
use crate::vr::description::{DrawingDescription, DrawingResources};
use crate::vr::fonts::FontSet;

/// Where a drawing's time comes from.
#[derive(Clone, Debug)]
pub enum DrawingTime {
    /// A fixed time, seconds (C# `DrawingSession.Time`).
    Fixed(f64),
    /// A playback controller advanced by the scene time (C# `DrawingSession.Playback`).
    Playback(PlaybackController),
}

/// What a drawing reports.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawingEvent {
    /// The drawing's time entered a cue of its timeline (a marker is entered and left in one
    /// frame).
    CueEntered(String),
    /// The drawing's time left a cue.
    CueLeft(String),
    /// A playback that does not loop reached its end.
    PlaybackEnded,
}

/// What was last rendered: the description's revision, the time and the size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rendered {
    revision: u64,
    time: f64,
    width: u32,
    height: u32,
}

/// A retained drawing (see the module's text). Lives on the thread that renders it (the session's
/// render thread): it is not `Send`, its description is.
pub struct Drawing {
    fonts: FontSet,
    registry: FontRegistry,
    built: Built,
    revision: u64,
    time: DrawingTime,
    /// The time the session was last brought to (None: not yet).
    applied: Option<(u64, f64)>,
    rendered: Option<Rendered>,
    scene: VectorScene,
    active_cues: Vec<String>,
    ended: bool,
    events: Vec<DrawingEvent>,
}

impl Drawing {
    /// A drawing made from a description, its resources and its fonts, at time 0 (fixed). The
    /// error says what in the description is wrong (an index out of range, a duplicate id or
    /// layer name, a value the session refuses).
    pub fn new(description: &DrawingDescription, resources: &DrawingResources, fonts: &FontSet) -> Result<Drawing, String> {
        let registry = fonts.registry();
        let built = build(description, resources, &registry, 0.0)?;
        ALIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(Drawing { fonts: fonts.clone(), registry, built, revision: 1, time: DrawingTime::Fixed(0.0), applied: None, rendered: None, scene: VectorScene::new(), active_cues: Vec::new(), ended: false, events: Vec::new() })
    }

    /// Replaces the whole description (a commit of the managed side). On an error the drawing
    /// keeps its previous description. The clock is kept; the next render draws.
    pub fn replace(&mut self, description: &DrawingDescription, resources: &DrawingResources) -> Result<(), String> {
        let built = build(description, resources, &self.registry, self.time())?;
        self.built = built;
        self.revision += 1;
        self.applied = None;
        Ok(())
    }

    /// Replaces the fonts (and rebuilds from `description`, which the new fonts lay out).
    pub fn replace_with_fonts(&mut self, description: &DrawingDescription, resources: &DrawingResources, fonts: &FontSet) -> Result<(), String> {
        let registry = fonts.registry();
        let built = build(description, resources, &registry, self.time())?;
        self.fonts = fonts.clone();
        self.registry = registry;
        self.built = built;
        self.revision += 1;
        self.applied = None;
        Ok(())
    }

    /// The fonts the drawing was made with.
    pub fn fonts(&self) -> &FontSet {
        &self.fonts
    }

    /// The clock.
    pub fn clock(&self) -> &DrawingTime {
        &self.time
    }

    /// Fixes the drawing's time (C# `DrawingSession.Time` without a playback controller).
    pub fn set_time(&mut self, seconds: f64) {
        self.time = DrawingTime::Fixed(if seconds.is_finite() { seconds } else { 0.0 });
    }

    /// Hands the clock to a playback controller (C# `session.Playback = controller`), or back to
    /// a fixed time at the controller's time (None).
    pub fn set_playback(&mut self, playback: Option<PlaybackController>) {
        self.ended = false;
        self.time = match playback {
            Some(p) => DrawingTime::Playback(p),
            None => DrawingTime::Fixed(self.time()),
        };
    }

    /// The playback controller, when the clock is one: its commands (play, pause, toggle, seek,
    /// seek by, step, restart, speed, loop, max step) take effect at the next advance.
    pub fn playback_mut(&mut self) -> Option<&mut PlaybackController> {
        match &mut self.time {
            DrawingTime::Playback(p) => Some(p),
            DrawingTime::Fixed(_) => None,
        }
    }

    /// The drawing's time now, seconds.
    pub fn time(&self) -> f64 {
        match &self.time {
            DrawingTime::Fixed(t) => *t,
            DrawingTime::Playback(p) => p.time(),
        }
    }

    /// Advances the clock by the scene time's step since the last frame (seconds; once per frame,
    /// before rendering). A fixed clock does not move. Returns the drawing's time.
    pub fn advance(&mut self, scene_step: f64) -> f64 {
        if let DrawingTime::Playback(p) = &mut self.time {
            p.advance(scene_step.max(0.0));
            if p.is_at_end() && !p.is_looping() && !self.ended {
                self.ended = true;
                self.events.push(DrawingEvent::PlaybackEnded);
            } else if !p.is_at_end() {
                self.ended = false;
            }
        }
        self.time()
    }

    /// Brings the session to the drawing's time (bindings, time windows, per-frame parts) and
    /// reports the cues crossed; nothing when it is there already.
    fn apply_time(&mut self) {
        let t = self.time();
        if self.applied == Some((self.revision, t)) {
            return;
        }
        self.built.session.set_time(t);
        if let Err(e) = self.built.update(t) {
            self.built.session.add_report(e);
        }
        if let Some(timeline) = &self.built.timeline {
            let now: Vec<String> = timeline.get_active_cues(t).iter().map(|c| c.name().to_string()).collect();
            for name in &now {
                if !self.active_cues.contains(name) {
                    self.events.push(DrawingEvent::CueEntered(name.clone()));
                }
            }
            for name in &self.active_cues {
                if !now.contains(name) {
                    self.events.push(DrawingEvent::CueLeft(name.clone()));
                }
            }
            self.active_cues = now;
        }
        self.applied = Some((self.revision, t));
    }

    /// True when the next [`Drawing::render`] at this size would draw (the description, the time
    /// or the size changed since the last render, or nothing was rendered yet).
    pub fn needs_render(&self, width: u32, height: u32) -> bool {
        self.rendered != Some(Rendered { revision: self.revision, time: self.time(), width, height })
    }

    /// Forgets the last render: the next render draws (after the texture was lost or reused).
    pub fn invalidate(&mut self) {
        self.rendered = None;
    }

    /// Renders the drawing into `view` (`width` x `height` texels, the format `renderer` was made
    /// for) when [`Drawing::needs_render`]; returns None and records NOTHING otherwise. When it
    /// draws, it clears the view to transparent first (in its own pass on `encoder`), then draws
    /// the whole drawing (premultiplied, see [`OffscreenRenderer`]). Submit the encoder afterwards.
    pub fn render(&mut self, gpu: &GpuContext, renderer: &mut OffscreenRenderer, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, width: u32, height: u32) -> Option<RenderStats> {
        if !self.needs_render(width, height) {
            return None;
        }
        Some(self.render_always(gpu, renderer, encoder, view, width, height))
    }

    /// Renders the drawing whether or not it changed (see [`Drawing::render`]): as a panel shows
    /// it, the surface cleared to the description's surface clear colour first (C#'s live render;
    /// see [`SessionRenderOptions::clear_surface`](crate::SessionRenderOptions::clear_surface)).
    pub fn render_always(&mut self, gpu: &GpuContext, renderer: &mut OffscreenRenderer, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, width: u32, height: u32) -> RenderStats {
        self.render_into(gpu, renderer, encoder, view, width, height, true)
    }

    /// Renders into `view`: `clear_surface` as a panel (C#'s live render) or not (an export).
    #[allow(clippy::too_many_arguments)]
    fn render_into(&mut self, gpu: &GpuContext, renderer: &mut OffscreenRenderer, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, width: u32, height: u32, clear_surface: bool) -> RenderStats {
        self.apply_time();
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("animation drawing clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        drop(_clear);
        let start = crate::rendering::cpu_clock_ms();
        self.scene.reset();
        self.built.render_options.clear_surface = clear_surface;
        self.built.session.render_with(&mut self.scene, width, height, &self.built.render_options);
        let record_ms = crate::rendering::cpu_clock_ms() - start;
        let mut stats = renderer.render(gpu, encoder, view, width, height, &self.scene);
        stats.record_ms = record_ms.max(0.0);
        self.rendered = Some(Rendered { revision: self.revision, time: self.time(), width, height });
        stats
    }

    /// Renders a WIPE between this drawing and `second` into the texture (C# `SessionWipe` between two sessions on one
    /// panel): each drawing at its own clock and with its own render options, the first cut away where the edge has
    /// passed, the second weighed by the soft band (see [`SessionWipe`](crate::SessionWipe)); at progress 0 and 1
    /// the one drawing is drawn as a plain render. The wipe's progress is a value the caller sets (C#'s application
    /// animates it from its frame's time): drawn whenever called, as [`Drawing::render_always`].
    #[allow(clippy::too_many_arguments)]
    pub fn render_wipe(&mut self, second: &mut Drawing, wipe: &crate::SessionWipe, gpu: &GpuContext, renderer: &mut OffscreenRenderer, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, width: u32, height: u32) -> RenderStats {
        self.apply_time();
        second.apply_time();
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("animation drawing wipe clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        drop(_clear);
        let start = crate::rendering::cpu_clock_ms();
        self.scene.reset();
        self.built.render_options.clear_surface = true;
        second.built.render_options.clear_surface = true;
        wipe.render_sessions(&mut self.scene, width, height, (&self.built.session, &self.built.render_options), (&second.built.session, &second.built.render_options));
        let record_ms = crate::rendering::cpu_clock_ms() - start;
        let mut stats = renderer.render(gpu, encoder, view, width, height, &self.scene);
        stats.record_ms = record_ms.max(0.0);
        // The texture no longer holds this drawing alone: the next plain render draws again.
        self.rendered = None;
        stats
    }

    /// The events since the last call (cues entered and left, playback ended).
    pub fn take_events(&mut self) -> Vec<DrawingEvent> {
        self.apply_time();
        std::mem::take(&mut self.events)
    }

    /// The reports of the drawing (what is not drawn and why; C# `TakeReports`).
    pub fn take_reports(&self) -> Vec<String> {
        self.built.session.take_reports()
    }

    /// The session the description was made into, brought to the drawing's time (read access:
    /// element queries, layout, geometry).
    pub fn session(&mut self) -> &DrawingSession {
        self.apply_time();
        &self.built.session
    }

    /// The session's id of a managed-side element id.
    pub fn element_id(&self, id: u32) -> Option<ElementId> {
        self.built.ids.get(&id).copied()
    }

    /// The element with a managed-side id, at the drawing's time (C# element queries).
    pub fn element(&mut self, id: u32) -> Option<&DrawingShape> {
        self.apply_time();
        let element = self.element_id(id)?;
        self.built.session.find_element(element)
    }

    /// An element's bounds with its transform applied, drawing units, at the drawing's time (C#
    /// `DrawingElement.GetTransformedBounds`); None for an unknown id or an element with no area.
    pub fn element_bounds(&mut self, id: u32) -> Option<RectangleF> {
        self.element(id)?.get_transformed_bounds()
    }

    /// Where a part of an SVG element is drawn at the drawing's time, drawing units (C#
    /// `DrawingSvgShape.GetPartBounds`: every node with the id, through its overrides and the fit);
    /// None for an unknown id, an element that is not an SVG document, or a part that draws nothing.
    pub fn svg_part_bounds(&mut self, id: u32, part: &str) -> Option<RectangleF> {
        self.apply_time();
        let time = self.time();
        let element = self.element_id(id)?;
        match self.built.session.find_element_mut(element)?.kind_mut() {
            crate::shapes::ShapeKind::Svg(svg) => svg.get_part_bounds(part, time),
            _ => None,
        }
    }

    /// Checks the drawing against a safe-area guide at its time (C# `CheckSafeArea`).
    pub fn check_safe_area(&mut self, guide: &SafeAreaGuide, frame_size: Option<(u32, u32)>, options: SafeAreaCheckOptions) -> Vec<SafeAreaFinding> {
        self.apply_time();
        self.built.session.check_safe_area(guide, frame_size, options)
    }

    /// A mask of the drawing at its time as `width` x `height` floats 0..1, rows from the top
    /// (C# `ExportMask`, which returns the plane's values). [`MaskMeaning::HardEdged`] is computed
    /// on the CPU from geometry (C#'s rule and arithmetic). `Coverage` and `VisibleAlpha` measure
    /// the DRAWN picture, so they are rendered on the GPU and read back, WAITING for it (slow;
    /// for tests and tools): the alpha of the layers drawn without the background - with every
    /// opacity for `VisibleAlpha`, with the session's and the layers' opacities at 1 for
    /// `Coverage` (C#'s meaning: ink and colour alpha count, layer and session opacities do not).
    pub fn export_mask(&mut self, gpu: &GpuContext, size: (u32, u32), meaning: MaskMeaning) -> Result<Vec<f32>, String> {
        self.apply_time();
        if meaning == MaskMeaning::HardEdged {
            return Ok(self.built.session.export_mask(size, meaning)?.data().to_vec());
        }
        let saved_options = self.built.render_options.clone();
        let saved_opacity = self.built.session.opacity();
        let saved_layers: Vec<(String, f32)> = self.built.session.layers().iter().map(|l| (l.name().to_string(), l.opacity())).collect();
        self.built.render_options.include_background = false;
        if meaning == MaskMeaning::Coverage {
            self.built.render_options.opacity = 1.0;
            self.built.session.set_opacity(1.0);
            for (name, _) in &saved_layers {
                if let Some(layer) = self.built.session.get_layer_mut(name) {
                    layer.set_opacity(1.0);
                }
            }
        }
        let pixels = self.export_pixels(gpu, size.0, size.1);
        self.built.render_options = saved_options;
        self.built.session.set_opacity(saved_opacity);
        for (name, opacity) in &saved_layers {
            if let Some(layer) = self.built.session.get_layer_mut(name) {
                layer.set_opacity(*opacity);
            }
        }
        Ok(pixels?.chunks_exact(4).map(|px| f32::from(px[3]) / 255.0).collect())
    }

    /// The drawing's ownership map at its time (C# `ExportOwnershipMap`): which element owns
    /// each pixel by the hard-edged pixel rule. Computed on the CPU.
    pub fn export_ownership_map(&mut self, size: (u32, u32)) -> Result<DrawingOwnershipMap, String> {
        self.apply_time();
        self.built.session.export_ownership_map(size)
    }

    /// Renders the drawing at its time into a texture of its own and reads it back, WAITING for
    /// the GPU (C# `ExportPixels`; slow - for tests and saving pictures): `width` x `height`
    /// straight-alpha sRGB-encoded RGBA, rows from the top.
    pub fn export_pixels(&mut self, gpu: &GpuContext, width: u32, height: u32) -> Result<Vec<u8>, String> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(format!("An export is 1 to 8192 pixels wide and high (it was {width} x {height})."));
        }
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor { label: Some("animation export"), size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut renderer = OffscreenRenderer::new(gpu, format);
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("animation export") });
        let rendered = self.rendered;
        // An export starts from transparent (C#'s ExportPixels): no surface clear.
        self.render_into(gpu, &mut renderer, &mut encoder, &view, width, height, false);
        self.rendered = rendered;
        let padded = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor { label: Some("animation export readback"), size: u64::from(padded * height), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) } }, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
        gpu.queue().submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = sender.send(r);
        });
        gpu.wait_idle()?;
        receiver.recv().map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let mapped = buffer.slice(..).get_mapped_range();
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            for px in mapped[row * padded as usize..row * padded as usize + width as usize * 4].chunks_exact(4) {
                out.extend_from_slice(&unpremultiply(px));
            }
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }
}

/// Drawings alive in the process (a debug counter: [`Drawing::alive`]).
static ALIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Drawing {
    /// How many drawings are alive in the process now (every session's and every service's): a
    /// debug counter for leak checks.
    pub fn alive() -> usize {
        ALIVE.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl std::fmt::Debug for Drawing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Drawing").field("revision", &self.revision).field("time", &self.time()).field("elements_with_ids", &self.built.ids.len()).finish_non_exhaustive()
    }
}

/// A texel of an sRGB texture holding PREMULTIPLIED colour (what the renderer writes) as
/// straight-alpha sRGB-encoded RGBA: decoded to linear, divided by alpha, encoded again.
pub(crate) fn unpremultiply(px: &[u8]) -> [u8; 4] {
    let to_linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let to_srgb = |c: f32| if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    let a = f32::from(px[3]) / 255.0;
    let un = |c: u8| if a > 0.0 { (to_srgb((to_linear(f32::from(c) / 255.0) / a).min(1.0)) * 255.0).round() as u8 } else { 0 };
    [un(px[0]), un(px[1]), un(px[2]), px[3]]
}

/// A map from managed-side ids to the session's (for tests).
#[cfg(test)]
pub(crate) fn ids_of(d: &Drawing) -> &std::collections::HashMap<u32, ElementId> {
    &d.built.ids
}
