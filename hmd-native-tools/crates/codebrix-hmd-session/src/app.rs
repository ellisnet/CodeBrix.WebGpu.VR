//! The session's application on the runtime: [`SessionApp`] implements
//! `codebrix_hmd_runtime::App`, so the runtime's frame loop (live on the headset, or the
//! offscreen runner of a headless session) drives it like any other VR application.
//!
//! The runtime calls [`App::update`] and then [`App::render`] once per frame, on the frame
//! loop's thread (a live session's render thread, or the thread calling a headless step),
//! after it has taken the head pose predicted for the frame's photon time and the
//! controllers' state for the same moment (`codebrix_hmd_runtime::live`); after the frame
//! is submitted it reports the GPU and refresh timing back ([`App::frame_timing`]).
//!
//! Each frame's update, in this order (the order matters): the head's and hands' world
//! matrices as of the play space before the commands; the committed command batches (whole
//! batches only, within the frame's apply budget: `frame_apply_budget` below); the GPU's error
//! reports and the runtime's events as session events; the 2D drawings' clocks; native
//! thumbstick locomotion inside the walk area (while the runtime's menu is closed and no
//! REALIGN is under way: the world is paused then), the fade and the vignette; the loading
//! state's step ([`crate::loading`]); the head- and hand-anchored instances again, after
//! locomotion; the panels placed for this frame's head and hands; then the frame's snapshot
//! is published ([`crate::frame`]) and the statistics written. So a command and the
//! locomotion of the same frame are both in the published play space, and everything a batch
//! changed is in the frame that applied it. Rendering prepares the application's 3D scene once
//! ([`crate::scene::SceneBridge`]: `codebrix_hmd_graphics::Scene` on the runtime's device),
//! records the frame's work that comes before the eyes and does not depend on them (shadow
//! maps, particle and wave-field steps, animated-texture frames, sprite canvases), then draws
//! the eyes in one of three ways:
//!
//! * ONE PASS for both eyes (multiview: the eye texture's 2-layer array view, `multiview_mask`
//!   0b11) when the multiview setting and the scene's policy say so and the device can: the
//!   scene and the application's panels in that pass;
//! * one pass PER EYE otherwise: the scene (hidden-area mask, opaque models and meshes, the
//!   ground, the sky, blended parts, glows, particles, the fade) and the panels in the same
//!   pass, so that a panel in the scene is hidden by what is nearer;
//! * the scene's OWN passes per eye when it needs them (the HDR path with its tone pass and
//!   bloom, or water with its per-eye capture): then the panels follow in a pass of their own,
//!   depth-tested against the scene's depth (resolved to one sample first under MSAA).
//!
//! The runtime then draws its own interface (controllers, activation flow, menu) in a pass of
//! its own over that, and the display corrects the picture for the lenses.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use codebrix_hmd_gpu::{GpuContext, GpuErrorSubscription};
use codebrix_hmd_graphics::{EyeCamera, MultiviewMode};
use codebrix_hmd_graphics::glam::Mat4;
use codebrix_hmd_runtime::boxes::DEPTH_FORMAT;
use codebrix_hmd_runtime::codebrix_hmd_core::Pose;
use codebrix_hmd_runtime::codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_runtime::{
    App, Control, EyeTargets, EyeView, FrameInput, Gpu, HandStatus, Locomotion, LocomotionStep, PanelId, PanelRenderer, Panels, RgbaImage, RuntimeEvent, WalkArea, wgpu,
};

use crate::commands::{APPLY_BUDGET, Command, LocomotionConfig};
use crate::events::{Event, EventKind};
use crate::frame::{FrameSnapshot, HandSnapshot};
use crate::handles::{Handle, HandleKind};
use crate::scene::{SceneBridge, pose_matrix};
use crate::session::Shared;

/// How the session's scene renders, fixed when the session opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Samples per pixel of the scene's passes: 1, or 4 (4x MSAA resolved into the eye
    /// textures; alpha-tested foliage then uses alpha-to-coverage).
    pub msaa: u32,
    /// The anisotropic filtering of textures (1 off, up to 16).
    pub max_anisotropy: u16,
    /// Both eyes in one pass: 0 automatic, 1 off, 2 on (a run-time setting from then on).
    pub multiview: u8,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions { msaa: 1, max_anisotropy: 1, multiview: crate::options::DEFAULT_MULTIVIEW }
    }
}

/// One application panel.
#[derive(Debug, Clone, Copy)]
struct PanelEntry {
    id: PanelId,
    /// The application wants it shown.
    visible: bool,
    /// It has received a picture (a panel is hidden until then).
    has_content: bool,
    /// Flashes per second of a text panel (0 steady).
    flash_rate: f32,
    /// Its picture is a sprite canvas of the scene (made for it, kept while it shows sprites).
    canvas: Option<(codebrix_hmd_graphics::SpriteCanvasId, (u32, u32))>,
}

/// The depth (and multisample colour) buffers of the eye passes, for one eye-texture size and
/// layer count (2: both eyes in one multiview pass, 2D-array views).
struct EyeBuffers {
    size: (u32, u32),
    layers: u32,
    depth: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
}

/// Resolving a multisampled depth buffer to one sample (its first) so that panels drawn after
/// the scene's own passes (HDR path, water) at one sample are depth-tested against it.
struct DepthResolve {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    target: Option<((u32, u32), wgpu::TextureView)>,
}

const DEPTH_RESOLVE_SHADER: &str = "@group(0) @binding(0) var depth: texture_depth_multisampled_2d;\n@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {\n    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - vec2<f32>(1.0);\n    return vec4<f32>(xy, 0.0, 1.0);\n}\n@fragment fn fs(@builtin(position) p: vec4<f32>) -> @builtin(frag_depth) f32 {\n    return textureLoad(depth, vec2<i32>(p.xy), 0);\n}\n";

impl DepthResolve {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-session depth resolve"), source: wgpu::ShaderSource::Wgsl(DEPTH_RESOLVE_SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-session depth resolve"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: true }, count: None }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-session depth resolve"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-session depth resolve"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(true), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[] }),
            multiview_mask: None,
            cache: None,
        });
        DepthResolve { pipeline, layout, target: None }
    }
}

/// A texture a panel shows instead of its own picture.
enum ExternalPicture {
    /// One picture for both eyes (premultiplied or not).
    Mono(wgpu::TextureView, bool),
    /// A two-layer texture: layer 0 the left eye's picture, layer 1 the right eye's (premultiplied or not).
    Stereo(wgpu::Texture, bool),
}

/// The session's application (see the [module documentation](self)).
pub struct SessionApp {
    shared: Arc<Shared>,
    frame: u64,
    panels: Panels,
    panel_entries: HashMap<Handle, PanelEntry>,
    panel_renderer: Option<PanelRenderer>,
    /// Textures to bind on panels (or unbind) before the next frame's panel preparation.
    pending_external: Vec<(PanelId, Option<ExternalPicture>)>,
    /// The depth resolve (made when panels are drawn after the scene's own passes under MSAA).
    depth_resolve: Option<DepthResolve>,
    scene: SceneBridge,
    /// The 2D drawings and the panels showing them.
    drawings: crate::drawings::DrawingHost,
    render_options: RenderOptions,
    gpu_errors: Option<GpuErrorSubscription>,
    buffers: Option<EyeBuffers>,
    /// The multiview setting in force (0 automatic, 1 off, 2 on).
    multiview: u8,
    /// Frames slower than this on the CPU (update or render, milliseconds) are reported in a
    /// Log event with what they did (from CODEBRIX_HMD_SLOW_FRAME_MS; 0: off).
    slow_frame_ms: f32,
    /// This frame's update: commands applied and their apply time (for the slow-frame report).
    last_apply: (u32, f32),
    /// This frame's render CPU time by stage (milliseconds): panels, before prepare, prepare,
    /// recording, after prepare (for the slow-frame report).
    last_render: [f32; 5],
    /// This frame's time (seconds since the session opened) and the head's and hands' world
    /// matrices (instance anchors).
    time: f64,
    anchors: [Option<Mat4>; 3],
    locomotion: Locomotion,
    loco: LocomotionConfig,
    walk: WalkArea,
    last_status: [u32; 2],
    head_tracked: Option<bool>,
    render_size: (u32, u32),
    /// The eye textures' size, once rendered.
    pub eye_texture_size: (u32, u32),
    scale_lowest: f32,
    uploads: VecDeque<(f64, u64)>,
    /// GPU times of the eye passes in the last second: (session time, milliseconds).
    gpu_times: VecDeque<(f64, f32)>,
    on_started: Option<Box<dyn FnOnce(Option<String>) + Send>>,
    /// The loading state ([`crate::loading`]).
    loading: crate::loading::Loading,
    /// A frame has been rendered (a loading display asked for before is complete at once).
    rendered_any: bool,
    /// The loading display was up for the last frame (its missed refreshes are counted apart).
    display_up: bool,
    /// Times the stages of each frame on the GPU ([`crate::pass_timer`]; None without timestamps).
    pass_timer: Option<crate::pass_timer::SessionPassTimer>,
    /// The newest lens-correction GPU time, milliseconds (live).
    lens_ms: f32,
}

impl SessionApp {
    /// The application of a session; `on_started` is called once the GPU is ready (with the
    /// GPU's adapter name when known).
    pub fn new(shared: Arc<Shared>, render_options: RenderOptions, on_started: Option<Box<dyn FnOnce(Option<String>) + Send>>) -> Self {
        Self {
            shared,
            frame: 0,
            panels: Panels::new(),
            panel_entries: HashMap::new(),
            panel_renderer: None,
            pending_external: Vec::new(),
            depth_resolve: None,
            scene: SceneBridge::default(),
            drawings: crate::drawings::DrawingHost::default(),
            render_options,
            gpu_errors: None,
            buffers: None,
            // CODEBRIX_HMD_MULTIVIEW (auto, off, on) overrides the application's setting: a
            // maintainer's switch for measuring both modes with the same program.
            multiview: match std::env::var("CODEBRIX_HMD_MULTIVIEW").ok().as_deref() {
                Some("auto") => 0,
                Some("off") => 1,
                Some("on") => 2,
                _ => render_options.multiview,
            },
            slow_frame_ms: std::env::var("CODEBRIX_HMD_SLOW_FRAME_MS").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0),
            last_apply: (0, 0.0),
            last_render: [0.0; 5],
            time: 0.0,
            anchors: [None; 3],
            locomotion: Locomotion::new(LocomotionConfig::default().settings),
            loco: LocomotionConfig::default(),
            walk: WalkArea::free(),
            last_status: [0; 2],
            head_tracked: None,
            render_size: (0, 0),
            eye_texture_size: (0, 0),
            scale_lowest: f32::INFINITY,
            uploads: VecDeque::new(),
            gpu_times: VecDeque::new(),
            on_started,
            loading: crate::loading::Loading::default(),
            rendered_any: false,
            display_up: false,
            pass_timer: None,
            lens_ms: 0.0,
        }
    }

    fn event(&self, kind: EventKind, time: f64) -> Event {
        Event::new(kind, self.frame, time)
    }

    /// A loading event for the application (and a line for its log).
    fn loading_event(&mut self, e: crate::loading::LoadingEvent) {
        let report = self.loading.report();
        let (frame, time) = self.shared.clock();
        let (kind, line) = match e {
            crate::loading::LoadingEvent::Ready => (EventKind::LoadingReady, format!("loading display: ready after {:.2} s ({} models; warmed in {} frames, {} pipelines made); fading out", report.last_seconds, report.readiness.models_done, report.warm_frames, report.warm_pipelines)),
            crate::loading::LoadingEvent::Ended => (EventKind::LoadingEnded, "loading display: gone".to_string()),
        };
        self.shared.log(crate::events::level::INFO, frame, time, &line);
        self.shared.events.push(Event { i0: report.readiness.models_done as i32, f0: report.last_seconds as f32, ..Event::new(kind, frame, time) });
    }

    /// The loading field's colour now (linear).
    fn loading_color(&self) -> [f32; 3] {
        self.loading.color()
    }

    /// Applies one command.
    fn apply(&mut self, command: Command, input: &FrameInput, control: &mut Control) {
        match command {
            Command::Settings(s) => {
                control.eye_separation = Some(s.eye_separation);
                control.recentre_on_put_on = Some(s.recentre_on_put_on);
                self.multiview = s.multiview;
            }
            Command::Destroy(h) => {
                self.drawings.detach(h);
                for panel in self.drawings.destroy(h) {
                    self.blank(panel);
                }
                if let Some(e) = self.panel_entries.remove(&h) {
                    self.panels.destroy(e.id);
                    if let (Some((canvas, _)), Some(scene)) = (e.canvas, self.scene.scene()) {
                        scene.destroy_sprite_canvas(canvas);
                    }
                }
                self.scene.destroy(h);
                self.shared.handles.release(h);
            }
            Command::Scene(c) => {
                let anchors = self.anchors;
                self.scene.unpaced = self.loading.unpaced();
                self.scene.apply(*c, &self.shared, &anchors);
            }
            Command::Loading(c) => {
                if let crate::loading::LoadingCommand::Begin(o) = &c {
                    let (frame, time) = self.shared.clock();
                    self.shared.log(crate::events::level::INFO, frame, time, &format!("loading display: up ({})", o.text.as_deref().unwrap_or("no line")));
                }
                // (A frame already run - drawn, or without a GPU stepped - is one the wearer may have
                // seen: the field fades in over it; before the first, it is complete at once.)
                self.loading.apply(c, self.time, self.rendered_any || self.frame > 1);
            }
            Command::InterfaceFont(l) => {
                let (frame, time) = self.shared.clock();
                self.shared.log(crate::events::level::INFO, frame, time, &format!("the library's own text: {}", l.as_ref().map_or("the built-in dot font".to_string(), |l| format!("the application's font {}", l.0.name()))));
                control.lettering = l;
            }
            Command::PanelText { handle, image, flash_rate } => {
                self.external_off(handle);
                let Some(e) = self.panel_entries.get_mut(&handle) else { return };
                self.panels.update(e.id, image, None);
                e.has_content = true;
                e.flash_rate = flash_rate;
                self.panels.set_visible(e.id, e.visible);
                self.shared.mark_ready(handle);
            }
            Command::PlaySpaceSet { yaw, offset } => {
                control.space.yaw = codebrix_hmd_runtime::playspace::wrap_angle(yaw);
                control.space.offset = offset;
                self.panels.reset_follow();
            }
            Command::PlaceHead { at, heading } => {
                control.space.place_head(&input.head_room, Vec3::new(at.x, 0.0, at.y), heading);
                self.panels.reset_follow();
            }
            Command::Recentre => control.recentre = true,
            Command::EyeHeight(h) => control.calibrated_eye_height = h,
            // Only the height of the play space's floor: native walking (after the commands, in
            // this same update) moves x and z and never the altitude, so neither undoes the other.
            Command::Altitude(a) => control.space.set_altitude(a),
            Command::Locomotion(c) => {
                self.loco = c;
                self.locomotion.settings = c.settings;
            }
            Command::WalkArea(a) => self.walk = a,
            Command::Realign => control.realign = true,
            Command::Activation(a) => control.activation = a,
            Command::Menu { entries, title, hint } => {
                control.menu.entries = entries;
                control.menu.title = title;
                control.menu.hint = hint;
            }
            Command::MenuEnabled(on) => control.menu.enabled = on,
            Command::MenuClose => control.menu_close = true,
            Command::PanelCreate { handle, placement } => {
                let id = self.panels.create(RgbaImage::filled(1, 1, [0; 4]), placement);
                self.panels.set_visible(id, false);
                self.panel_entries.insert(handle, PanelEntry { id, visible: true, has_content: false, flash_rate: 0.0, canvas: None });
            }
            Command::PanelPlace { handle, placement } => {
                if let Some(e) = self.panel_entries.get(&handle) {
                    self.panels.place(e.id, placement);
                }
            }
            Command::PanelVisible { handle, visible } => {
                if let Some(e) = self.panel_entries.get_mut(&handle) {
                    e.visible = visible;
                    self.panels.set_visible(e.id, visible && e.has_content);
                }
            }
            Command::PanelPixels { handle, width, height, dirty, rgba } => {
                self.external_off(handle);
                let Some(e) = self.panel_entries.get_mut(&handle) else { return };
                // (A stereo panel given one picture becomes mono: a new picture, whatever its size.)
                let same_size = self.panels.image(e.id).is_some_and(|i| (i.width, i.height) == (width, height)) && e.has_content && !self.panels.is_stereo(e.id);
                match dirty {
                    Some(rect) if same_size => {
                        self.panels.write_pixels(e.id, rect, &rgba, rect.width as usize * 4);
                    }
                    Some(rect) => {
                        // A new size: a new (transparent) picture with the rectangle in it.
                        self.panels.update(e.id, RgbaImage::filled(width, height, [0; 4]), None);
                        self.panels.write_pixels(e.id, rect, &rgba, rect.width as usize * 4);
                    }
                    None => self.panels.update(e.id, RgbaImage { width, height, pixels: rgba }, None),
                }
                e.has_content = true;
                e.flash_rate = 0.0;
                self.panels.set_visible(e.id, e.visible);
                self.shared.mark_ready(handle);
            }
            Command::PanelPixelsStereo { handle, width, height, left, right } => {
                // A stereo panel of this size keeps what an eye not given shows; anything else
                // becomes one of this size with both eyes transparent first.
                let kept = self.panel_entries.get(&handle).is_some_and(|e| e.has_content && self.panels.is_stereo(e.id) && self.panels.image(e.id).is_some_and(|i| (i.width, i.height) == (width, height)));
                if !kept {
                    self.external_off(handle);
                }
                let Some(e) = self.panel_entries.get_mut(&handle) else { return };
                if !kept {
                    self.panels.set_stereo(e.id, RgbaImage::filled(width, height, [0; 4]), RgbaImage::filled(width, height, [0; 4]));
                }
                for (eye, change) in [(0usize, left), (1, right)] {
                    let Some((dirty, rgba)) = change else { continue };
                    let rect = dirty.unwrap_or(codebrix_hmd_runtime::PixelRect { x: 0, y: 0, width, height });
                    self.panels.write_eye_pixels(e.id, eye, rect, &rgba, rect.width as usize * 4);
                }
                e.has_content = true;
                e.flash_rate = 0.0;
                self.panels.set_visible(e.id, e.visible);
                self.shared.mark_ready(handle);
            }
            Command::PanelTexture { handle, texture } => {
                let Some(e) = self.panel_entries.get(&handle).copied() else { return };
                match self.scene.texture_view(texture) {
                    Some((view, size)) => {
                        self.drop_canvas(handle);
                        // (A drawing it showed is let go: its texture is no longer what the panel shows.)
                        self.drawings.detach(handle);
                        self.show_external(handle, e.id, view, size, false);
                    }
                    None => {
                        if self.scene.scene().is_some() {
                            self.scene_error(format!("the panel's texture {:#x} does not exist (destroyed, or its creation failed)", texture.0));
                        }
                    }
                }
            }
            Command::PanelSprites { handle, list } => {
                let Some(e) = self.panel_entries.get(&handle).copied() else { return };
                // (A drawing it showed is let go: the sprites' canvas is what the panel shows now.)
                if self.drawings.is_attached(handle) {
                    self.drawings.detach(handle);
                    if let Some(scene) = self.scene.scene()
                        && let Some((canvas, _)) = self.panel_entries.get_mut(&handle).and_then(|e| e.canvas.take())
                    {
                        // A canvas kept from before the drawing is made again, so the panel is bound to it anew.
                        scene.destroy_sprite_canvas(canvas);
                    }
                }
                match self.draw_sprites(handle, &list) {
                    Ok(Some((view, size))) => self.show_external(handle, e.id, view, size, true),
                    Ok(None) => {}
                    Err(why) => self.scene_error(why),
                }
            }
            Command::Drawing(c) => {
                let blank_panel = match c.as_ref() {
                    crate::drawings::DrawingCommand::Attach { panel, spec: None } => Some(*panel),
                    _ => None,
                };
                let failed = match c.as_ref() {
                    crate::drawings::DrawingCommand::Scene { handle, .. } | crate::drawings::DrawingCommand::Clock { handle, .. } => *handle,
                    crate::drawings::DrawingCommand::Attach { panel, .. } => *panel,
                    crate::drawings::DrawingCommand::Create(h) => *h,
                    _ => Handle(0),
                };
                match self.drawings.apply(*c, &self.shared) {
                    Ok(Some(shown)) => {
                        let panel = shown.panel;
                        if let Some(e) = self.panel_entries.get(&panel).copied() {
                            self.drop_canvas(panel);
                            if shown.stereo {
                                self.show_external_stereo(panel, e.id, shown.texture, shown.size);
                            } else {
                                self.show_external(panel, e.id, shown.view, shown.size, true);
                            }
                        }
                    }
                    Ok(None) => {
                        if let Some(panel) = blank_panel
                            && self.panel_entries.contains_key(&panel)
                        {
                            self.blank(panel);
                        }
                    }
                    Err(why) => {
                        let (frame, time) = self.shared.clock();
                        self.shared.events.push(Event { handle: failed.0, ..Event::new(EventKind::ResourceFailed, frame, time) }.text(&why));
                    }
                }
            }
            Command::Quit => control.quit = true,
        }
    }

    /// The panel shows nothing (it showed a drawing that went away): hidden until new content.
    fn blank(&mut self, handle: Handle) {
        self.drop_canvas(handle);
        if let Some(e) = self.panel_entries.get_mut(&handle) {
            e.has_content = false;
            self.panels.set_visible(e.id, false);
            self.panels.set_pixel_size(e.id, None);
            self.pending_external.push((e.id, None));
        }
    }

    fn scene_error(&mut self, why: String) {
        let (frame, time) = self.shared.clock();
        self.shared.events.push(Event::new(EventKind::GraphicsError, frame, time).text(&why));
    }

    /// The panel shows its own picture again (a texture or a canvas it showed is let go).
    fn external_off(&mut self, handle: Handle) {
        self.drop_canvas(handle);
        self.drawings.detach(handle);
        if let Some(e) = self.panel_entries.get(&handle) {
            self.panels.set_pixel_size(e.id, None);
            self.pending_external.push((e.id, None));
        }
    }

    fn drop_canvas(&mut self, handle: Handle) {
        if let Some(e) = self.panel_entries.get_mut(&handle)
            && let Some((canvas, _)) = e.canvas.take()
            && let Some(scene) = self.scene.scene()
        {
            scene.destroy_sprite_canvas(canvas);
        }
    }

    /// The panel shows a texture of the scene from the next frame.
    fn show_external(&mut self, handle: Handle, id: PanelId, view: wgpu::TextureView, size: (u32, u32), premultiplied: bool) {
        self.show_picture(handle, id, ExternalPicture::Mono(view, premultiplied), size);
    }

    /// The panel shows a two-layer texture of drawings (premultiplied; a picture per eye) from the
    /// next frame.
    fn show_external_stereo(&mut self, handle: Handle, id: PanelId, texture: wgpu::Texture, size: (u32, u32)) {
        self.show_picture(handle, id, ExternalPicture::Stereo(texture, true), size);
    }

    fn show_picture(&mut self, handle: Handle, id: PanelId, picture: ExternalPicture, size: (u32, u32)) {
        // A panel showing a texture made elsewhere keeps a one-pixel mono picture of its own.
        if self.panels.is_stereo(id) {
            self.panels.update(id, RgbaImage::filled(1, 1, [0; 4]), None);
        }
        self.panels.set_pixel_size(id, Some(size));
        self.pending_external.push((id, Some(picture)));
        if let Some(e) = self.panel_entries.get_mut(&handle) {
            e.has_content = true;
            e.flash_rate = 0.0;
            self.panels.set_visible(e.id, e.visible);
        }
        self.shared.mark_ready(handle);
    }

    /// Draws a sprite list into the panel's canvas (made, or made again at a new size): the
    /// canvas's view and size when the panel must be (re)bound to it, None when it already is.
    fn draw_sprites(&mut self, handle: Handle, spec: &crate::commands::SpriteSpec) -> Result<Option<(wgpu::TextureView, (u32, u32))>, String> {
        use codebrix_hmd_graphics as g;
        use codebrix_hmd_graphics::glam::{Affine2, Vec2};
        let blend = match spec.blend {
            0 => g::BlendPreset::Opaque,
            1 => g::BlendPreset::AlphaBlend,
            2 => g::BlendPreset::PremultipliedAlpha,
            3 => g::BlendPreset::Additive,
            4 => g::BlendPreset::Multiply,
            5 => g::BlendPreset::PremultipliedAdditive,
            6 => g::BlendPreset::PremultipliedMultiply,
            b => return Err(format!("sprite blend {b} is not a blend preset (0 to 6)")),
        };
        let mut list = g::SpriteList::new(Affine2::IDENTITY, blend);
        list.use_nearest_filtering(spec.nearest);
        for item in &spec.items {
            let t = item.transform;
            list.set_transform(Affine2::from_cols_array(&[t[0], t[1], t[2], t[3], t[4], t[5]]));
            let color = g::Color4::new(item.color[0], item.color[1], item.color[2], item.color[3]);
            let [x, y, w, h] = item.dest;
            let rect = g::RectangleF::new(x, y, w, h);
            let p = item.points;
            match item.kind {
                0 | 1 => {
                    let Some(texture) = item.texture.and_then(|h| self.scene.texture_of(h)) else {
                        return Err("a sprite's texture does not exist (destroyed, or its creation failed)".to_string());
                    };
                    let [sx, sy, sw, sh] = item.source;
                    let source = g::RectangleF::new(sx, sy, if sw > 0.0 { sw } else { f32::INFINITY }, if sh > 0.0 { sh } else { f32::INFINITY });
                    list.draw_quad(texture, p, source, color);
                }
                2 => list.fill_rectangle(rect, color),
                3 => list.draw_rectangle(rect, color, item.thickness),
                4 => list.draw_line(p[0], p[1], color, item.thickness),
                5 => list.fill_triangle(p[0], p[1], p[2], color),
                6 => list.fill_quad(p[0], p[1], p[2], p[3], color),
                7 => list.fill_circle(p[0], w.max(h) * 0.5, color, item.segments),
                8 => list.draw_circle(p[0], w.max(h) * 0.5, color, g::CircleOptions { thickness: item.thickness, segments: item.segments }),
                9 => {
                    let font = item.font.ok_or_else(|| "a sprite's text names no font".to_string())?;
                    let font = crate::fonts::outline_font(font).map_err(|e| format!("a sprite's text: {e}"))?;
                    list.draw_text(&font, &item.text, item.text_size, p[0], color);
                }
                k => return Err(format!("sprite kind {k} is not known (0 to 9)")),
            }
        }
        let _ = Vec2::ZERO;
        let size = (spec.width.max(1), spec.height.max(1));
        let Some(scene) = self.scene.scene() else { return Ok(None) };
        let current = self.panel_entries.get(&handle).and_then(|e| e.canvas);
        let (canvas, fresh) = match current {
            Some((c, s)) if s == size => (c, false),
            other => {
                if let Some((old, _)) = other {
                    scene.destroy_sprite_canvas(old);
                }
                let options = g::SpriteCanvasOptions { width: size.0, height: size.1, label: Some("codebrix-hmd-session panel sprites".to_string()), ..g::SpriteCanvasOptions::default() };
                (scene.create_sprite_canvas(&options).map_err(|e| format!("a panel's sprite canvas could not be made: {e}"))?, true)
            }
        };
        if let Some(e) = self.panel_entries.get_mut(&handle) {
            e.canvas = Some((canvas, size));
        }
        scene.set_sprites(canvas, &list).map_err(|e| format!("a panel's sprites could not be drawn: {e}"))?;
        if !fresh {
            return Ok(None);
        }
        let view = scene.sprite_canvas_texture(canvas).and_then(|t| scene.texture_view(t)).ok_or_else(|| "a panel's sprite canvas has no texture".to_string())?;
        Ok(Some((view, size)))
    }

    /// The head's and hands' world matrices this frame (`None` for a hand without a pose).
    fn anchor_matrices(&self, input: &FrameInput, control: &Control) -> [Option<Mat4>; 3] {
        let head = control.space.pose_to_world(&input.head_room);
        let hand = |i: usize| {
            let h = &input.hands[i];
            h.pose_room.filter(|_| matches!(h.status, HandStatus::Parked | HandStatus::Ready)).map(|p| pose_matrix(&control.space.pose_to_world(&p)))
        };
        [Some(pose_matrix(&head)), hand(0), hand(1)]
    }

    /// The runtime's events of this frame as session events.
    fn events(&mut self, input: &FrameInput) {
        let t = input.time;
        for e in &input.events {
            let ev = match e {
                RuntimeEvent::Recentred => self.event(EventKind::Recentred, t),
                RuntimeEvent::Aligned(h) => self.event(EventKind::Aligned, t).hand(h.index()),
                RuntimeEvent::AlignFailed(h, why) => self.event(EventKind::AlignFailed, t).hand(h.index()).text(why),
                RuntimeEvent::TapRefused(h, hint, why) => {
                    self.shared.log(crate::events::level::INFO, self.frame, t, &format!("{h:?} controller: menu tap refused: {why}"));
                    self.event(EventKind::TapRefused, t).hand(h.index()).text(hint)
                }
                RuntimeEvent::Straightened(h, turned) => Event { f0: *turned, ..self.event(EventKind::Straightened, t).hand(h.index()) },
                RuntimeEvent::StraightenedOnReturn(h, turned) => Event { f0: *turned, ..self.event(EventKind::StraightenedOnReturn, t).hand(h.index()) },
                RuntimeEvent::PutOn => self.event(EventKind::PutOn, t),
                RuntimeEvent::TakenOff => self.event(EventKind::TakenOff, t),
                RuntimeEvent::VolumeUp => self.event(EventKind::VolumeUp, t),
                RuntimeEvent::VolumeDown => self.event(EventKind::VolumeDown, t),
                RuntimeEvent::ControllerNotice(line) => self.event(EventKind::ControllerNotice, t).text(line),
                RuntimeEvent::MenuOpened => self.event(EventKind::MenuOpened, t),
                RuntimeEvent::MenuMoved(id) => Event { i0: *id, ..self.event(EventKind::MenuMoved, t) },
                RuntimeEvent::MenuClosed => self.event(EventKind::MenuClosed, t),
                RuntimeEvent::MenuChosen(id) => Event { i0: *id, ..self.event(EventKind::MenuChosen, t) },
                RuntimeEvent::RealignStarted => self.event(EventKind::RealignStarted, t),
                RuntimeEvent::RealignFinished => self.event(EventKind::RealignFinished, t),
            };
            self.shared.events.push(ev);
        }
        // Controllers appearing and going away, and the head's camera tracking.
        for (i, h) in input.hands.iter().enumerate() {
            let status = u32::from(h.status != HandStatus::Absent);
            if status != self.last_status[i] {
                let kind = if status == 1 { EventKind::ControllerConnected } else { EventKind::ControllerLost };
                self.shared.events.push(self.event(kind, t).hand(i));
                self.last_status[i] = status;
            }
        }
        if self.head_tracked.is_some_and(|was| was != input.head_position_tracked) {
            let kind = if input.head_position_tracked { EventKind::HeadPositionRegained } else { EventKind::HeadPositionLost };
            self.shared.events.push(self.event(kind, t));
        }
        self.head_tracked = Some(input.head_position_tracked);
    }
}

impl App for SessionApp {
    fn start_lines(&self) -> Vec<String> {
        vec!["codebrix-hmd session: the application's scene is described through the C interface".to_string()]
    }

    fn init_gpu(&mut self, gpu: &Gpu<'_>) {
        let context = GpuContext::from_device(gpu.device.clone(), gpu.queue.clone(), "");
        self.gpu_errors = Some(context.subscribe_errors());
        let samples = if self.render_options.msaa >= 4 { 4 } else { 1 };
        self.scene.init(&context, gpu.eye_format, DEPTH_FORMAT, samples, self.render_options.max_anisotropy.clamp(1, 16), gpu.optics);
        self.drawings.init_gpu(&context);
        let samples = self.scene.scene().map_or(1, |s| s.options().sample_count);
        let mut panels = PanelRenderer::with_samples(gpu, Some(DEPTH_FORMAT), samples);
        // Multiview's pipelines now when it may be used (not in the middle of a walk).
        let multiview_possible = self.scene.scene().is_some_and(|s| s.multiview_supported());
        if multiview_possible && self.multiview != 1 {
            panels.ensure_multiview(gpu);
            if let Some(scene) = self.scene.scene() {
                scene.set_multiview(multiview_mode(self.multiview));
            }
        }
        self.panel_renderer = Some(panels);
        // The stages of each frame, timed when the device writes timestamps.
        self.pass_timer = crate::pass_timer::SessionPassTimer::new(gpu.device, gpu.queue, self.shared.headless);
        if let (Some(t), Some(scene)) = (&self.pass_timer, self.scene.scene()) {
            scene.set_pass_timer(Some(t.timer()));
        }
        self.shared.set_gpu(gpu.adapter_name, gpu.device.clone(), gpu.queue.clone());
        // The eye textures' size is known now (a session's info has it before the first frame).
        self.shared.set_render_info(gpu.eye_texture_size, false);
        if let Some(started) = self.on_started.take() {
            started(Some(gpu.adapter_name.to_string()));
        }
    }

    fn update(&mut self, input: &FrameInput, control: &mut Control) {
        let begun = Instant::now();
        self.frame += 1;
        self.time = input.time;
        self.shared.set_clock(self.frame, input.time);
        // The head's and hands' world matrices (as of the play space before this frame's
        // commands; instances anchored to them follow below, after locomotion).
        self.anchors = self.anchor_matrices(input, control);
        if self.shared.quit_requested() {
            control.quit = true;
        }
        // Commands: whole batches, within the budget.
        let mut applied = 0u32;
        let mut first = true;
        // (Under the loading display a frame may take longer: commands are applied at full speed.
        // A headless step applies everything queued before it: see `frame_apply_budget`.)
        let budget = frame_apply_budget(self.shared.headless, self.loading.apply_budget(APPLY_BUDGET));
        while let Some(batch) = self.shared.queue.take_next(begun, budget, first) {
            first = false;
            for command in batch.commands.iter().cloned() {
                self.apply(command, input, control);
                applied += 1;
            }
            self.shared.queue.applied(&batch);
        }
        let apply_ms = begun.elapsed().as_secs_f32() * 1000.0;
        self.last_apply = (applied, apply_ms);
        if let Some(errors) = &self.gpu_errors {
            for e in errors.take() {
                self.shared.events.push(self.event(EventKind::GraphicsError, input.time).text(&e.to_string()));
            }
        }
        self.events(input);
        // The 2D drawings' clocks, cues and published clocks (after this frame's commands).
        self.drawings.advance(f64::from(input.dt), self.frame, input.time, &self.shared);
        // Native locomotion, inside the walk area (not while the menu is open or a REALIGN
        // waits: the world is paused then).
        let mut step = LocomotionStep::default();
        control.vignette = 0.0;
        if self.loco.enabled && !input.menu_open && !input.realigning {
            let stick = |i: usize| input.hands[i.min(1)].thumbstick;
            let walk = &self.walk;
            step = self.locomotion.update(&mut control.space, &input.head_room, stick(self.loco.move_hand), stick(self.loco.turn_hand), input.dt, &|a, b| walk.constrain(a, b));
            if self.loco.vignette {
                control.vignette = step.speed_fraction.max(if step.turned != 0.0 { 1.0 } else { 0.0 });
            }
        }
        control.vignette = control.vignette.max(self.scene.vignette);
        let fade = self.scene.fade;
        control.fade = [fade.color.x, fade.color.y, fade.color.z, fade.amount.clamp(0.0, 1.0)];
        // The loading display: its phase for this frame, from the scene's readiness.
        let (display, happened) = self.loading.update(input.time, input.dt, self.scene.readiness());
        self.display_up = display.is_some();
        control.loading = display;
        if let Some(e) = happened {
            self.loading_event(e);
        }
        // Without a GPU nothing is drawn, so nothing is warmed: warming ends at once.
        if self.loading.warming()
            && self.scene.scene().is_none()
            && let Some(e) = self.loading.nothing_to_warm()
        {
            self.loading_event(e);
        }
        // Instances anchored to the head or a hand, after this frame's locomotion.
        self.anchors = self.anchor_matrices(input, control);
        self.scene.follow_anchors(&self.anchors);
        // Flashing text panels: shown in the first half of each period.
        for e in self.panel_entries.values() {
            if e.flash_rate > 0.0 && e.has_content {
                let on = (input.time * f64::from(e.flash_rate) * 2.0).floor() as i64 % 2 == 0;
                self.panels.set_visible(e.id, e.visible && on);
            }
        }
        // The panels for this frame's head and hands.
        let head_world = control.space.pose_to_world(&input.head_room);
        let hands_world: [Option<Pose>; 2] = [0, 1].map(|i| {
            let h = &input.hands[i];
            h.pose_room.filter(|_| matches!(h.status, HandStatus::Parked | HandStatus::Ready)).map(|p| control.space.pose_to_world(&p))
        });
        // (Panels following the gaze keep their height above the play space's floor: its altitude.)
        self.panels.set_floor(control.space.altitude);
        self.panels.resolve_moving(&head_world, hands_world, input.dt);
        // Publish.
        let snapshot = FrameSnapshot {
            frame: self.frame,
            time: input.time,
            dt: input.dt,
            render_scale: input.render_scale,
            head_room: input.head_room,
            head_world,
            head_position_tracked: input.head_position_tracked,
            worn: input.worn == Some(true),
            menu_open: input.menu_open,
            realigning: input.realigning,
            headless: self.shared.headless,
            hands: [0, 1].map(|i| HandSnapshot::of(&input.hands[i], &control.space)),
            lens_separation_mm: input.lens_separation.map_or(f32::NAN, |m| m * 1000.0),
            eye_separation_mm: input.eye_separation * 1000.0,
            play_space: control.space,
            locomotion: step,
            menu_highlighted: input.menu_highlighted,
            events_pending: self.shared.events.len() as u32,
            render_size: self.render_size,
            loading: self.loading.phase() as u32,
        };
        self.shared.frames.publish(snapshot);
        // Statistics.
        self.scale_lowest = self.scale_lowest.min(input.render_scale);
        while self.uploads.front().is_some_and(|(t, _)| input.time - t > 1.0) {
            self.uploads.pop_front();
        }
        let (waiting, bytes) = self.shared.queue.waiting();
        let texture_bytes = self.panel_entries.values().flat_map(|e| [self.panels.image(e.id), self.panels.right_image(e.id)]).flatten().map(|i| u64::from(i.width) * u64::from(i.height) * 4).sum();
        let mut stats = self.shared.stats.lock().unwrap_or_else(|e| e.into_inner());
        stats.frames = self.frame;
        stats.render_scale = input.render_scale;
        stats.render_scale_lowest = self.scale_lowest;
        stats.cpu_apply_ms = apply_ms;
        stats.cpu_update_ms = begun.elapsed().as_secs_f32() * 1000.0;
        stats.commands_applied = applied;
        stats.batches_waiting = waiting as u32;
        stats.queue_bytes_used = bytes;
        stats.upload_bytes_last_second = self.uploads.iter().map(|u| u.1).sum();
        stats.panels = self.panel_entries.len() as u32;
        stats.panel_texture_bytes = texture_bytes;
        stats.loading_phase = self.loading.phase() as u32;
        drop(stats);
        *self.shared.loading.lock().unwrap_or_else(|e| e.into_inner()) = self.loading.report();
    }

    fn render(&mut self, gpu: &Gpu<'_>, targets: EyeTargets<'_>, views: &[EyeView; 2]) -> wgpu::CommandBuffer {
        let begun = Instant::now();
        self.render_size = targets.viewport;
        self.eye_texture_size = targets.size;
        let Some(panel_renderer) = self.panel_renderer.as_mut() else {
            return gpu.device.create_command_encoder(&Default::default()).finish();
        };
        // The 2D drawings of shown panels that changed, into their textures (submitted first).
        let shown_ids: HashSet<PanelId> = self.panels.shown().map(|v| v.id).collect();
        // Under the loading display every attached drawing is drawn, shown or not (its first
        // redraw must not come after the display has gone).
        let every = self.loading.draw_every_drawing();
        let shown: HashSet<Handle> = self.panel_entries.iter().filter(|(_, e)| every || shown_ids.contains(&e.id)).map(|(h, _)| *h).collect();
        // The shown panels' sizes and distances (a stereo drawing's comfort limit).
        let eyes_mid = (views[0].position + views[1].position) * 0.5;
        let eye_separation = views[0].position.distance(views[1].position);
        let geometry: HashMap<Handle, crate::drawings::PanelGeometry> = self
            .panel_entries
            .iter()
            .filter_map(|(h, e)| self.panels.shown().find(|v| v.id == e.id).map(|v| (*h, crate::drawings::PanelGeometry { width: v.size.x, distance: v.world.position.distance(eyes_mid), eye_separation })))
            .collect();
        let drawing_stats = self.drawings.render(&shown, &geometry);
        self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()).drawings = drawing_stats;
        // What the stereo shifts were drawn with, for the application (only when some redraw happened).
        if drawing_stats.rendered > 0 || !self.shared.stereo_states.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            let states: HashMap<Handle, crate::drawings::StereoState> = self.panel_entries.keys().filter_map(|h| self.drawings.stereo_state(*h).map(|s| (*h, s))).collect();
            *self.shared.stereo_states.lock().unwrap_or_else(|e| e.into_inner()) = states;
        }
        for line in self.drawings.take_logs() {
            let (frame, time) = self.shared.clock();
            self.shared.log(crate::events::level::INFO, frame, time, &line);
        }
        for (id, picture) in self.pending_external.drain(..) {
            match picture {
                None => panel_renderer.set_external(gpu, id, None),
                Some(ExternalPicture::Mono(view, premultiplied)) => panel_renderer.set_external(gpu, id, Some((&view, premultiplied))),
                Some(ExternalPicture::Stereo(texture, premultiplied)) => panel_renderer.set_external_stereo(gpu, id, Some((&texture, premultiplied))),
            }
        }
        panel_renderer.prepare(gpu, &mut self.panels, views);
        let mut marks = [Instant::now(); 5];
        if panel_renderer.last_upload_bytes > 0 {
            let time = self.shared.clock().1;
            self.uploads.push_back((time, panel_renderer.last_upload_bytes as u64));
        }
        // The scene: models ready since the last frame, then the frame's preparation (once
        // for both eyes), its events and the published tables.
        let anchors = self.anchors;
        self.scene.before_prepare(&self.shared, &anchors);
        marks[1] = Instant::now();
        let eyes = [0, 1].map(|i| EyeCamera::new(views[i].view, views[i].projection));
        self.rendered_any = true;
        let Some(scene) = self.scene.scene() else {
            return gpu.device.create_command_encoder(&Default::default()).finish();
        };
        // Under the complete loading field the world is not drawn: the scene is prepared (models
        // that finished loading are added, the tables published) and the eyes only cleared.
        if self.loading.world_hidden() {
            scene.prepare(self.time, &eyes);
            let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-session loading") });
            let timed = self.pass_timer.as_ref().is_some_and(|t| t.times(self.frame));
            let timer = self.pass_timer.as_ref().map(|t| t.timer());
            if let Some(t) = &timer {
                t.begin_frame(&mut encoder, self.frame, timed);
            }
            let clear = {
                let c = self.loading_color();
                wgpu::Color { r: f64::from(c[0]), g: f64::from(c[1]), b: f64::from(c[2]), a: 1.0 }
            };
            for (i, ts) in targets.timestamps.into_iter().enumerate() {
                if let Some(t) = &timer {
                    t.mark(&mut encoder, i as u8);
                }
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("codebrix-hmd-session loading clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: targets.views[i], depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: ts,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }
            if let Some(t) = &timer {
                t.mark(&mut encoder, codebrix_hmd_gpu::pass_timer::IDLE);
            }
            let frame = self.frame;
            self.scene.after_prepare(&self.shared, frame);
            self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()).cpu_record_ms = begun.elapsed().as_secs_f32() * 1000.0;
            return encoder.finish();
        }
        // Warming under the loading field: the world is drawn completely, its fade held off.
        let warming = self.loading.warming();
        let held_fade = scene.fade();
        if warming && held_fade.amount > 0.0 {
            scene.set_fade(codebrix_hmd_graphics::FadeSettings { amount: 0.0, ..held_fade });
        }
        // One pass for both eyes only with the eye texture's array view, and never for a frame
        // the scene draws in passes of its own (HDR path, water).
        let own_passes = scene.needs_own_passes();
        let mode = if targets.array_view.is_none() || own_passes { MultiviewMode::Off } else { multiview_mode(self.multiview) };
        scene.set_multiview(mode);
        scene.prepare(self.time, &eyes);
        marks[2] = Instant::now();
        let one_pass = scene.multiview_frame() && targets.array_view.is_some();
        let samples = scene.options().sample_count;
        let clear = scene.clear_color();
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-session eyes") });
        let [left_ts, right_ts] = targets.timestamps;
        // The stages of this frame: the work before the eyes, each eye (one figure for both in one
        // pass), and inside the scene's own passes the water's capture, the tone pass and bloom,
        // and the panels after them; the runtime marks its interface.
        let timed = self.pass_timer.as_ref().is_some_and(|t| t.times(self.frame));
        let timer = self.pass_timer.as_ref().map(|t| t.timer());
        let mark = |encoder: &mut wgpu::CommandEncoder, stage: u8| {
            if let Some(t) = &timer {
                t.mark(encoder, stage);
            }
        };
        if let Some(t) = &timer {
            t.begin_frame(&mut encoder, self.frame, timed);
            t.set_frame_flags(if one_pass { 2 } else { 0 });
        }
        mark(&mut encoder, codebrix_hmd_gpu::pass_timer::stage::BEFORE_EYES);
        // The frame's work before the eyes (shadow maps, compute steps, canvases, animated
        // frames); it takes the beginning timestamp when it records anything.
        let begin_taken = scene.render_shadows(&mut encoder, left_ts.clone());
        let left_ts = if begin_taken { None } else { left_ts };
        let size = targets.size;
        if own_passes {
            // The scene's own passes; the panels after them against its depth.
            let panels_shown = panel_renderer.has_shown();
            if panels_shown && samples > 1 {
                panel_renderer.ensure_one_sample(gpu);
            }
            for (i, ts) in [left_ts, right_ts].into_iter().enumerate() {
                mark(&mut encoder, i as u8);
                if !panels_shown {
                    scene.render_eye(&mut encoder, i, targets.views[i], targets.viewport, ts);
                    continue;
                }
                let device = gpu.device;
                let viewport = targets.viewport;
                let target = targets.views[i];
                let resolve = &mut self.depth_resolve;
                let panels: &PanelRenderer = panel_renderer;
                let mut after = |encoder: &mut wgpu::CommandEncoder, depth: &wgpu::TextureView| {
                    let depth = if samples > 1 {
                        let r = resolve.get_or_insert_with(|| DepthResolve::new(device));
                        if r.target.as_ref().is_none_or(|t| t.0 != size) {
                            let view = device
                                .create_texture(&wgpu::TextureDescriptor { label: Some("codebrix-hmd-session resolved depth"), size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: DEPTH_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[] })
                                .create_view(&Default::default());
                            r.target = Some((size, view));
                        }
                        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-session depth resolve"), layout: &r.layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(depth) }] });
                        let resolved = &r.target.as_ref().expect("made above").1;
                        {
                            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("codebrix-hmd-session depth resolve"),
                                color_attachments: &[],
                                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: resolved, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                                timestamp_writes: None,
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                            pass.set_viewport(0.0, 0.0, viewport.0 as f32, viewport.1 as f32, 0.0, 1.0);
                            pass.set_pipeline(&r.pipeline);
                            pass.set_bind_group(0, &group, &[]);
                            pass.draw(0..3, 0..1);
                        }
                        resolved.clone()
                    } else {
                        depth.clone()
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some(if i == 0 { "codebrix-hmd-session left eye panels" } else { "codebrix-hmd-session right eye panels" }),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_viewport(0.0, 0.0, viewport.0 as f32, viewport.1 as f32, 0.0, 1.0);
                    if samples > 1 {
                        panels.draw_one_sample(&mut pass, i);
                    } else {
                        panels.draw(&mut pass, i);
                    }
                };
                scene.render_eye_then(&mut encoder, i, target, viewport, ts, &mut after);
            }
        } else {
            // The session's depth (and multisample) buffers: 2 layers for a one-pass frame.
            let layers = if one_pass { 2 } else { 1 };
            if self.buffers.as_ref().is_none_or(|b| b.size != size || b.layers != layers) {
                let view = wgpu::TextureViewDescriptor { dimension: Some(if layers > 1 { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 }), ..Default::default() };
                let make = |format: wgpu::TextureFormat, label: &str| {
                    gpu.device
                        .create_texture(&wgpu::TextureDescriptor {
                            label: Some(label),
                            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
                            mip_level_count: 1,
                            sample_count: samples,
                            dimension: wgpu::TextureDimension::D2,
                            format,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                            view_formats: &[],
                        })
                        .create_view(&view)
                };
                let depth = make(DEPTH_FORMAT, "codebrix-hmd-session depth");
                let msaa = (samples > 1).then(|| make(gpu.eye_format, "codebrix-hmd-session multisample"));
                self.buffers = Some(EyeBuffers { size, layers, depth, msaa });
            }
            let buffers = self.buffers.as_ref().expect("made above");
            let pass_for = |encoder: &'_ mut wgpu::CommandEncoder, target: &wgpu::TextureView, label: &str, ts: Option<wgpu::RenderPassTimestampWrites<'_>>, mask: Option<std::num::NonZeroU32>| -> wgpu::RenderPass<'static> {
                let (view, resolve) = match &buffers.msaa {
                    Some(m) => (m, Some(target)),
                    None => (target, None),
                };
                let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: resolve,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store } },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &buffers.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                    timestamp_writes: ts,
                    occlusion_query_set: None,
                    multiview_mask: mask,
                });
                pass.forget_lifetime()
            };
            if one_pass {
                let array = targets.array_view.expect("checked above");
                // One pass: the beginning and end timestamps on it.
                let ts = match (&left_ts, &right_ts) {
                    (Some(l), Some(r)) => Some(wgpu::RenderPassTimestampWrites { query_set: l.query_set, beginning_of_pass_write_index: l.beginning_of_pass_write_index, end_of_pass_write_index: r.end_of_pass_write_index }),
                    (None, Some(r)) => Some(r.clone()),
                    (Some(l), None) => Some(l.clone()),
                    (None, None) => None,
                };
                mark(&mut encoder, codebrix_hmd_gpu::pass_timer::stage::LEFT_EYE);
                let mut pass = pass_for(&mut encoder, array, "codebrix-hmd-session both eyes", ts, std::num::NonZeroU32::new(0b11));
                pass.set_viewport(0.0, 0.0, targets.viewport.0 as f32, targets.viewport.1 as f32, 0.0, 1.0);
                scene.draw_eyes(&mut pass);
                panel_renderer.draw_multiview(&mut pass);
            } else {
                for (i, ts) in [left_ts, right_ts].into_iter().enumerate() {
                    mark(&mut encoder, i as u8);
                    let mut pass = pass_for(&mut encoder, targets.views[i], if i == 0 { "codebrix-hmd-session left eye" } else { "codebrix-hmd-session right eye" }, ts, None);
                    pass.set_viewport(0.0, 0.0, targets.viewport.0 as f32, targets.viewport.1 as f32, 0.0, 1.0);
                    scene.draw_eye(&mut pass, i);
                    panel_renderer.draw(&mut pass, i);
                }
            }
        }
        mark(&mut encoder, codebrix_hmd_gpu::pass_timer::IDLE);
        marks[3] = Instant::now();
        if warming && held_fade.amount > 0.0 {
            scene.set_fade(held_fade);
        }
        let frame = self.frame;
        self.scene.after_prepare(&self.shared, frame);
        marks[4] = Instant::now();
        let ms = |a: Instant, b: Instant| b.saturating_duration_since(a).as_secs_f32() * 1000.0;
        self.last_render = [ms(begun, marks[0]), ms(marks[0], marks[1]), ms(marks[1], marks[2]), ms(marks[2], marks[3]), ms(marks[3], marks[4])];
        self.shared.set_render_info(size, one_pass);
        // The ray table, once a ray cast was asked for.
        if self.shared.ray_wanted.load(std::sync::atomic::Ordering::Relaxed) {
            let instances = self.scene.ray_instances();
            let panels = self.panel_entries.iter().filter_map(|(h, e)| self.panels.shown().find(|v| v.id == e.id).map(|v| (*h, v.world, v.size, v.pixel_size))).collect();
            *self.shared.rays.lock().unwrap_or_else(|e| e.into_inner()) = crate::session::RayTable { panels, instances };
        }
        let commands = encoder.finish();
        let record_ms = begun.elapsed().as_secs_f32() * 1000.0;
        self.shared.stats.lock().unwrap_or_else(|e| e.into_inner()).cpu_record_ms = record_ms;
        // The model pipelines this frame made on the render thread (diagnostics, and warming).
        let made = self.scene.scene().map(|s| s.take_pipelines_made()).unwrap_or_default();
        if warming {
            // A quiet frame: no pipeline made, no drawing redrawn, no command applied, and a quick
            // recording (a lazily made pipeline of the scene costs a frame tens of milliseconds).
            let busy = u32::from(record_ms > WARM_QUIET_RECORD_MS);
            if let Some(e) = self.loading.warm_frame(made.len() as u32 + busy, drawing_stats.rendered, self.last_apply.0, self.shared.headless) {
                self.loading_event(e);
            }
        }
        if self.slow_frame_ms > 0.0 && (record_ms > self.slow_frame_ms || self.last_apply.1 > self.slow_frame_ms) {
            let (frame, time) = self.shared.clock();
            let r = self.last_render;
            let line = format!(
                "slow frame {frame}: {} commands applied in {:.2} ms, render recorded in {record_ms:.2} ms (panels {:.2}, models ready {:.2}, prepare {:.2}, record {:.2}, publish {:.2}; {} of {} models ready)",
                self.last_apply.0,
                self.last_apply.1,
                r[0],
                r[1],
                r[2],
                r[3],
                r[4],
                self.scene.ready_model_count(),
                self.scene.model_count()
            );
            let breakdown = self.scene.scene().map(|s| s.prepare_breakdown_ms()).unwrap_or_default();
            let line = format!("{line}; prepare: loads {:.2}, models {:.2}, meshes {:.2}, rest {:.2} ms", breakdown[0], breakdown[1], breakdown[2], breakdown[3]);
            let line = if made.is_empty() { line } else { format!("{line}; pipelines made: {}", made.join(" | ")) };
            self.shared.log(crate::events::level::INFO, frame, time, &line);
        }
        commands
    }

    fn lens_timing(&mut self, ms: f64) {
        self.lens_ms = ms as f32;
    }

    fn pass_marks(&self) -> Option<Arc<dyn codebrix_hmd_runtime::PassMarks>> {
        self.pass_timer.as_ref().map(|t| t.marks())
    }

    fn frame_timing(&mut self, gpu_ms: Option<f64>, missed: bool) {
        let time = self.shared.clock().1;
        self.loading.frame_timing(missed, self.display_up);
        // The stages' GPU times that came back.
        let passes = self.pass_timer.as_ref().and_then(|t| t.submitted());
        if let Some(ms) = gpu_ms {
            self.gpu_times.push_back((time, ms as f32));
        }
        while self.gpu_times.front().is_some_and(|(t, _)| time - t > 1.0) {
            self.gpu_times.pop_front();
        }
        if missed && self.slow_frame_ms > 0.0 {
            let (frame, t) = self.shared.clock();
            let r = self.last_render;
            let line = format!("missed refresh at frame {frame}: update {} commands {:.2} ms, render {:.2} ms (panels {:.2}, models ready {:.2}, prepare {:.2}, record {:.2}, publish {:.2}), GPU {}", self.last_apply.0, self.last_apply.1, r.iter().sum::<f32>(), r[0], r[1], r[2], r[3], r[4], gpu_ms.map_or("-".to_string(), |g| format!("{g:.2} ms")));
            self.shared.log(crate::events::level::INFO, frame, t, &line);
        }
        let mut stats = self.shared.stats.lock().unwrap_or_else(|e| e.into_inner());
        if missed {
            stats.missed_frames += 1;
            if self.display_up {
                stats.missed_frames_loading += 1;
            }
        }
        if let Some(ms) = gpu_ms {
            stats.gpu_ms_last = ms as f32;
        }
        if !self.gpu_times.is_empty() {
            stats.gpu_ms_mean = self.gpu_times.iter().map(|g| g.1).sum::<f32>() / self.gpu_times.len() as f32;
            stats.gpu_ms_max = self.gpu_times.iter().map(|g| g.1).fold(0.0, f32::max);
        }
        if let Some(p) = passes {
            stats.pass_ms = p.ms;
            // The lens correction is timed by the display; a frame's 2D redraws by the drawings'
            // own timestamp pair (their newest, while the last frame redrew any).
            stats.pass_ms[codebrix_hmd_gpu::pass_timer::stage::LENS as usize] = self.lens_ms;
            if stats.drawings.rendered > 0 {
                stats.pass_ms[codebrix_hmd_gpu::pass_timer::stage::PANELS as usize] += stats.drawings.gpu_ms;
            }
            stats.pass_flags = 1 | (p.flags & 2);
            stats.pass_frame = p.frame;
        }
    }

    fn status_lines(&self) -> Vec<String> {
        let (waiting, bytes) = self.shared.queue.waiting();
        vec![format!("session: {} panels, {} batches ({} bytes) waiting, {} events queued", self.panel_entries.len(), waiting, bytes, self.shared.events.len())]
    }
}

/// The scene's multiview mode for the setting (0 automatic, 1 off, 2 on).
fn multiview_mode(setting: u8) -> MultiviewMode {
    match setting {
        1 => MultiviewMode::Off,
        2 => MultiviewMode::On,
        _ => MultiviewMode::Auto,
    }
}

/// A warming frame recorded in more CPU time than this (milliseconds) is not quiet: something was
/// made on the render thread (a pipeline of the scene's own, a buffer, a bind group).
const WARM_QUIET_RECORD_MS: f32 = 4.0;

/// The handle kind of panels (shorthand for the session's checks).
pub const PANEL: HandleKind = HandleKind::Panel;

/// The command budget of one frame. A LIVE frame stops applying batches once `live` has been
/// used (the rest waits for the next frame, so a flood of commands never costs a refresh). A
/// HEADLESS step has no wall-clock budget: its frames are simulated, and a budget measured in
/// real time would make what a step applies - and so every picture and number after it -
/// depend on how busy the machine is (OBSERVED: with a wall-clock budget, two captures of one
/// script differed now and then on a loaded machine). It applies every batch queued before the
/// step.
pub(crate) fn frame_apply_budget(headless: bool, live: std::time::Duration) -> std::time::Duration {
    if headless { std::time::Duration::MAX } else { live }
}
