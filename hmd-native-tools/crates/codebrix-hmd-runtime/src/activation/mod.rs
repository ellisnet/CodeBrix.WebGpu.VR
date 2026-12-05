//! The runtime's own interface: the controllers' ACTIVATION FLOW and the hold-MENU menu,
//! run and drawn by the runtime for every application (on the headset and offscreen).
//!
//! Every application gets it:
//!
//! * the controllers drawn as boxes in their plate colours with their L and R letters
//!   ([`draw`]); a PARKED controller (not following the hand until a short tap of its MENU
//!   button aligns it: the menu button alignment rule of
//!   `codebrix_hmd_tracking::controllers`) drawn striped where it waits, with a pulsing
//!   magenta menu button and a bouncing yellow arrow over it; the arrow green and still
//!   when a tap would count (the ready cue) and flashing red for
//!   [`REFUSED_FLASH_SECONDS`] after a refused tap;
//! * the translucent camera GHOSTS of parked controllers (where the cameras see them; for
//!   drawing only, never handed to the application);
//! * HOLD TO STRAIGHTEN's (and STRAIGHTEN ON RETURN's) green plate flash for
//!   [`STRAIGHTENED_FLASH_SECONDS`];
//! * the large CENTRAL PLATE ([`plate`]) with the activation instruction and the
//!   connection-lost messages through the scheduler of [`prompts`] (every message up long
//!   enough to read), pre-empted for [`plate::REFUSAL_SECONDS`], flashing, by a refused
//!   tap's hint ("RIGHT: BRING IT CLOSER / THEN TAP MENU") while a controller is parked;
//! * the hold-MENU MENU ([`crate::menu`]) with its ring, its entries and the controllers'
//!   pointing rays while it is open; its built-ins act here (RESUME closes, REALIGN parks
//!   every controller and the runtime then waits until none that is connected is parked:
//!   [`crate::FrameInput::realigning`], RECENTRE recentres);
//! * the comfort vignette ([`comfort`]) at the strength the application asks for;
//! * the application's fade over the whole view ([`Control::fade`]): over the picture, the
//!   controllers in the hand and the vignette, under the parked controllers, their ghosts and
//!   arrows, the pointer rays, the plate and the menu (what the wearer needs to see then).
//!
//! The application chooses what is shown ([`ActivationSettings`]), supplies the menu's
//! entries and is told what happens through [`crate::RuntimeEvent`]s (so it pauses its world
//! while the menu is open and plays its own sounds; the runtime has no sound).
//!
//! # Frame order
//!
//! The frame loops call [`Interface::update`] after the controllers' snapshot and before
//! the application's update (the menu and the activation state for this frame; events added
//! to the frame's input), [`Interface::layout`] after it (where everything is drawn, with
//! the play space as the application left it), then render the application and, in a pass
//! of its own per eye, [`Interface::render`] over the application's picture, with a depth
//! buffer of its own (so a controller is never hidden by the scene; it is held in front of
//! the wearer), in this order: the boxes under the fade (the controllers in the hand, the
//! comfort vignette), the application's fade, the loading display's field, the boxes over
//! the fade (parked controllers, their ghosts and arrows, the pointer rays), then the
//! panels (the central plate, the menu and its ring, the loading line).
//!
//! The activation flow exists because of the device: a controller of this family gets its
//! orientation from its own motion sensor, which gives its tilt (from gravity) but not its
//! heading; the heading is unknown when it connects and drifts afterwards, so it must be
//! lined up with the head before its pose means anything. The rule for doing that (a short tap of the MENU button while the controller is
//! held where its parked picture is shown, judged by the cameras when they track the LEDs) is
//! the menu button alignment rule, implemented in `codebrix_hmd_tracking::controllers`; this
//! module only shows the wearer what to do and what happened.

pub mod comfort;
pub mod draw;
pub mod loading;
pub mod plate;
pub mod prompts;

use codebrix_hmd_core::glam::Vec3;
use codebrix_hmd_core::{Hand, Pose};
use codebrix_hmd_display::wgpu;

use crate::app::{Control, EyeView, Gpu};
use crate::boxes::{BoxRenderer, DEPTH_FORMAT, Environment, Instance};
use crate::input::{FrameInput, HandStatus, RuntimeEvent};
use crate::menu::{Menu, MenuInput, MenuOutcome, MenuPanels, REALIGN, RECENTRE};
use crate::panels::{PanelRenderer, Panels};
use draw::ControllerLook;
use plate::CentralPlate;
use prompts::{PromptScheduler, activation_text_for, outage_text};

/// How long a parked controller's arrow flashes red after a refused tap, seconds.
pub const REFUSED_FLASH_SECONDS: f64 = 1.5;
/// How long an active controller's plate flashes green after HOLD TO STRAIGHTEN (or
/// STRAIGHTEN ON RETURN) set its heading, seconds.
pub const STRAIGHTENED_FLASH_SECONDS: f64 = 0.5;
/// A pointing ray that meets no panel is drawn this long, metres.
pub const POINTER_LENGTH: f32 = 3.0;
/// A parked controller the cameras judge but have not seen (no ghost) for this long, seconds:
/// the plate says to hold it up until its ghost shows.
pub const UNSEEN_HINT_SECONDS: f64 = 1.5;

/// What the runtime shows of the activation flow (the application's choice; everything on
/// by default).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivationSettings {
    /// Draw the controllers in the hand. A PARKED controller - one waiting for its alignment
    /// tap - is always drawn, with its arrow and (with the cameras on) its camera ghost, whatever
    /// this says: alignment required with nothing to line up with is not allowed
    /// ([`crate::input::ControllerUse`]).
    pub show_controllers: bool,
    /// Has no effect: a parked controller's camera ghost is always drawn when the cameras
    /// judge its tap (the field is kept so that settings written with it still read; see
    /// [`crate::input::ControllerUse`]).
    pub show_ghosts: bool,
    /// Show the central plate's connection messages. What a parked controller needs - the
    /// activation instruction and a refused tap's hint - is shown whatever this says.
    pub show_prompts: bool,
    /// Draw the controllers' pointing rays while the menu is open.
    pub show_pointer_rays: bool,
}

impl Default for ActivationSettings {
    fn default() -> Self {
        Self { show_controllers: true, show_ghosts: true, show_prompts: true, show_pointer_rays: true }
    }
}

/// The runtime's interface; see the [module documentation](self).
pub struct Interface {
    menu: Menu,
    menu_panels: MenuPanels,
    plate: CentralPlate,
    prompts: PromptScheduler,
    panels: Panels,
    /// What is drawn over the fade (parked controllers, ghosts, pointer rays) and under it (the
    /// controllers in the hand, the comfort vignette); see [`Control::fade`].
    boxes: Vec<Instance>,
    boxes_under: Vec<Instance>,
    /// The fade over the view this frame (linear rgb, amount).
    fade: [f32; 4],
    /// Per hand: until when (seconds) its parked arrow flashes after a refused tap.
    refused_until: [f64; 2],
    /// Per hand: since when (seconds) a parked controller the cameras judge has had no ghost.
    unseen_since: [Option<f64>; 2],
    /// Per hand: until when its plate flashes green (straightened).
    straightened_until: [f64; 2],
    /// The newest refused tap's hint for the plate, and until when it shows.
    refusal: Option<(String, f64)>,
    /// REALIGN chosen: waiting until no connected controller is parked any more (`true`
    /// once a parked one has been seen, so that the frame of the request, before the
    /// controllers are parked, does not end it at once).
    realigning: Option<bool>,
    /// Per hand: a controller has been connected and streaming in this session (for the
    /// connection-lost messages).
    ever_connected: [bool; 2],
    /// The menu buttons' hold progress this frame (for the ring).
    hold: Option<f32>,
    /// Events for the next frame's input (a REALIGN the application asked for).
    pending: Vec<RuntimeEvent>,
    /// The loading display of this frame ([`Control::loading`]) and its line.
    loading: Option<loading::LoadingDisplay>,
    loading_line: loading::LoadingLine,
    renderer: Option<InterfaceRenderer>,
}

impl Default for Interface {
    fn default() -> Self {
        Self::new()
    }
}

impl Interface {
    /// Nothing shown yet.
    pub fn new() -> Self {
        Self {
            menu: Menu::default(),
            menu_panels: MenuPanels::default(),
            plate: CentralPlate::default(),
            prompts: PromptScheduler::default(),
            panels: Panels::new(),
            boxes: Vec::new(),
            boxes_under: Vec::new(),
            fade: [0.0; 4],
            refused_until: [f64::NEG_INFINITY; 2],
            unseen_since: [None; 2],
            straightened_until: [f64::NEG_INFINITY; 2],
            refusal: None,
            realigning: None,
            ever_connected: [false; 2],
            hold: None,
            pending: Vec::new(),
            loading: None,
            loading_line: loading::LoadingLine::default(),
            renderer: None,
        }
    }

    /// Whether menu-button taps go to the menu now (it is open) instead of aligning.
    pub fn captures_taps(&self) -> bool {
        self.menu.is_open()
    }

    /// Whether the menu is open.
    pub fn menu_open(&self) -> bool {
        self.menu.is_open()
    }

    /// Whether a REALIGN is under way (some connected controller still parked after it).
    pub fn realigning(&self) -> bool {
        self.realigning.is_some()
    }

    /// The central plate's text now (`None`: hidden), for tests and logs.
    pub fn plate_text(&self) -> Option<&str> {
        self.plate.text()
    }

    /// The boxes over the fade of the last [`layout`](Self::layout) (parked controllers, ghosts, rays; for tests).
    pub fn boxes(&self) -> &[Instance] {
        &self.boxes
    }

    /// The boxes drawn under the fade (the controllers in the hand, the comfort vignette).
    pub fn boxes_under(&self) -> &[Instance] {
        &self.boxes_under
    }

    /// The interface's own panels (plate, ring, menu, loading line; for tests).
    pub fn panels(&self) -> &Panels {
        &self.panels
    }

    /// The loading display of the last [`layout`](Self::layout) (`None`: none), for tests.
    pub fn loading(&self) -> Option<&loading::LoadingDisplay> {
        self.loading.as_ref()
    }

    /// The loading line's panel and size (metres), once made (for tests).
    pub fn loading_line(&self) -> (Option<crate::panels::PanelId>, codebrix_hmd_core::glam::Vec2) {
        (self.loading_line.panel(), self.loading_line.size())
    }

    /// The central plate's size now, metres (for tests).
    pub fn plate_size(&self) -> codebrix_hmd_core::glam::Vec2 {
        self.plate.size()
    }

    /// Before the application's update: the menu and the activation state for this frame.
    /// Adds the menu's and REALIGN's events to `input.events`, fills `input`'s menu and
    /// realign state, and acts on `control` (RECENTRE and REALIGN chosen; a close asked
    /// for by the application with [`Control::menu_close`]).
    pub fn update(&mut self, input: &mut FrameInput, control: &mut Control) {
        let time = input.time;
        for e in &input.events {
            match e {
                RuntimeEvent::Straightened(h, _) | RuntimeEvent::StraightenedOnReturn(h, _) => {
                    self.straightened_until[h.index()] = time + STRAIGHTENED_FLASH_SECONDS;
                }
                RuntimeEvent::TapRefused(h, hint, _) => {
                    // The menu button alignment rule: a tap counts only with the controller
                    // seen held where it is shown; a refused one changes nothing but says,
                    // large and central, what to change.
                    self.refused_until[h.index()] = time + REFUSED_FLASH_SECONDS;
                    let hand = if *h == Hand::Left { "LEFT" } else { "RIGHT" };
                    self.refusal = Some((format!("{hand}: {}\nTHEN TAP MENU", hint.to_uppercase()), time + plate::REFUSAL_SECONDS));
                }
                _ => {}
            }
        }
        let mut events = std::mem::take(&mut self.pending);
        // Inputs only: nothing is ever parked, so REALIGN is not offered and a realign is ignored.
        if control.controller_use == crate::input::ControllerUse::InputsOnly {
            control.menu.entries.retain(|e| e.id != REALIGN);
            control.realign = false;
        }
        if control.menu_close {
            control.menu_close = false;
            if self.menu.close() {
                events.push(RuntimeEvent::MenuClosed);
            }
        }
        let head = control.space.pose_to_world(&input.head_room);
        let hands = world_hands(input, control);
        // (The play space's altitude: the loading line and an open menu stay with the wearer.)
        self.panels.set_floor(control.space.altitude);
        self.panels.resolve(&head, hands);
        let pointed = if self.menu.is_open() {
            [Hand::Left, Hand::Right].iter().find_map(|&hand| {
                let i = hand.index();
                let p = hands[i].filter(|_| input.hands[i].status == HandStatus::Ready)?;
                self.menu_panels.item_at(&self.panels, p.position, p.orientation * Vec3::NEG_Z)
            })
        } else {
            None
        };
        let stick = |i: usize| input.hands[i].thumbstick.y;
        // While the loading display is asked for, the menu cannot be used (and an open one closes).
        let loading = control.loading.is_some();
        if loading && self.menu.close() {
            events.push(RuntimeEvent::MenuClosed);
        }
        let usable = control.menu.enabled && !control.menu.entries.is_empty() && !loading;
        let menu_input = MenuInput {
            hold_completed: input.hands.iter().any(|h| h.menu.hold_completed),
            tap: input.hands.iter().any(|h| h.menu.tap),
            stick: if stick(0).abs() > stick(1).abs() { stick(0) } else { stick(1) },
            pointed,
            trigger: input.hands.iter().map(|h| h.trigger).fold(0.0, f32::max),
        };
        self.hold = input.hands.iter().filter_map(|h| h.menu.hold_progress).reduce(f32::max).filter(|_| usable);
        let outcomes = if loading { Vec::new() } else { self.menu.step(&control.menu, &menu_input) };
        for outcome in outcomes {
            events.push(match outcome {
                MenuOutcome::Opened => RuntimeEvent::MenuOpened,
                MenuOutcome::Moved(id) => RuntimeEvent::MenuMoved(id),
                MenuOutcome::Closed => RuntimeEvent::MenuClosed,
                MenuOutcome::Chosen(id) => {
                    match id {
                        REALIGN => {
                            // Parked before the next frame; each controller is then aligned by
                            // its own menu tap, judged as at the start (the trigger that chose
                            // REALIGN is no tap; a menu button already down counts only after
                            // its release: `crate::controllers::Controllers::realign`).
                            control.realign = true;
                            self.realigning = Some(false);
                        }
                        RECENTRE => control.recentre = true,
                        _ => {}
                    }
                    RuntimeEvent::MenuChosen(id)
                }
            });
            if outcome == MenuOutcome::Chosen(REALIGN) {
                events.push(RuntimeEvent::RealignStarted);
            }
        }
        if let Some(seen) = self.realigning {
            if input.hands.iter().any(|h| h.status == HandStatus::Parked) {
                self.realigning = Some(true);
            } else if seen {
                self.realigning = None;
                events.push(RuntimeEvent::RealignFinished);
            }
        }
        for i in 0..2 {
            if matches!(input.hands[i].status, HandStatus::Parked | HandStatus::Ready) && !input.hands[i].silent {
                self.ever_connected[i] = true;
            }
        }
        input.events.extend(events);
        input.menu_open = self.menu.is_open();
        input.menu_highlighted = self.menu.highlighted(&control.menu);
        input.realigning = self.realigning.is_some();
    }

    /// After the application's update: where everything is drawn this frame, with the play
    /// space as the application left it.
    pub fn layout(&mut self, input: &FrameInput, control: &Control) {
        let time = input.time;
        // A REALIGN the application asked for itself ([`Control::realign`]) is waited for
        // as one chosen in the menu; its start is reported with the next frame.
        // (Inputs only: nothing is ever parked; a realign is ignored.)
        if control.realign && self.realigning.is_none() && control.controller_use == crate::input::ControllerUse::Tracked {
            self.realigning = Some(false);
            self.pending.push(RuntimeEvent::RealignStarted);
        }
        let settings = control.activation;
        let head = control.space.pose_to_world(&input.head_room);
        let hands = world_hands(input, control);
        // (After the application's update: this frame's altitude carries the loading line and an
        // open menu with the wearer.)
        self.panels.set_floor(control.space.altitude);
        let face = control.lettering.as_ref();
        // The loading display: the activation flow waits while it is asked for.
        self.loading = control.loading.clone();
        let loading = self.loading.is_some();
        self.loading_line.show(&mut self.panels, face, self.loading.as_ref());
        // The menu and the ring.
        self.menu_panels.update_in(&mut self.panels, face, &self.menu, &control.menu, &head, self.hold);
        // The central plate: what is due goes through the scheduler (every message stays up
        // long enough to read; a controller out is one message whether it is absent,
        // silent or failing to start); a refused tap's hint pre-empts it while it lasts
        // (flashing) and while a controller is parked.
        let parked = input.hands.iter().any(|h| h.status == HandStatus::Parked);
        let refusal = self.refusal.as_ref().filter(|(_, until)| time < *until).map(|(t, _)| t.clone());
        let out = [0, 1].map(|i| {
            let h = &input.hands[i];
            self.ever_connected[i] && (matches!(h.status, HandStatus::Absent | HandStatus::Calibrating) || h.silent)
        });
        // A parked controller that the cameras judge but do not see (no ghost) for a moment: say
        // what to do, large and central, instead of the instruction to line it up.
        for i in 0..2 {
            let h = &input.hands[i];
            let unseen = h.status == HandStatus::Parked && control.taps_judged && h.ghost.is_none();
            self.unseen_since[i] = if unseen { Some(self.unseen_since[i].unwrap_or(time)) } else { None };
        }
        let unseen = [0, 1].map(|i| self.unseen_since[i].is_some_and(|since| time - since >= UNSEEN_HINT_SECONDS));
        let due = self.prompts.update(time, [outage_text(out), activation_text_for(parked, control.taps_judged, unseen)]);
        let (text, flash) = match refusal {
            Some(t) if parked => (Some(t), true),
            _ => (due, false),
        };
        // Not while the menu is open: the menu is what the wearer reads then, and the
        // head-locked plate would cover its middle entries (the scheduler goes on, so a
        // message still due shows again when the menu closes).
        // (What a parked controller needs is shown whatever the application chose.)
        let text = text.filter(|_| (settings.show_prompts || parked) && !self.menu.is_open() && !loading);
        self.plate.show_in(&mut self.panels, face, text.as_deref(), flash, time as f32);
        self.panels.resolve_moving(&head, hands, input.dt);
        // The controllers, their ghosts and rays: a controller in the hand goes under the fade,
        // what activation needs over it.
        self.boxes.clear();
        self.boxes_under.clear();
        self.fade = control.fade;
        for hand in [Hand::Left, Hand::Right] {
            let i = hand.index();
            let h = &input.hands[i];
            let Some(pose) = hands[i] else { continue };
            let is_parked = h.status == HandStatus::Parked;
            // While loading: only a controller in the hand, under the loading field.
            if loading && is_parked {
                continue;
            }
            if settings.show_controllers || is_parked {
                let look = match (is_parked, time < self.refused_until[i], h.tap_ready) {
                    (true, true, _) => ControllerLook::ParkedRefused,
                    (true, false, true) => ControllerLook::ParkedReady,
                    (true, false, false) => ControllerLook::Parked,
                    _ if time < self.straightened_until[i] => ControllerLook::Straightened,
                    _ => ControllerLook::Active,
                };
                draw::controller_drawing(hand, pose, look, time as f32, if is_parked { &mut self.boxes } else { &mut self.boxes_under });
            }
            if is_parked
                && let Some((ghost, fade)) = h.ghost
            {
                // (The ghost goes to the drawing only, in world coordinates: menu button
                // alignment rule.)
                draw::ghost_boxes(hand, control.space.pose_to_world(&ghost), fade, &mut self.boxes);
            }
            if self.menu.is_open() && settings.show_pointer_rays && h.status == HandStatus::Ready {
                let dir = pose.orientation * Vec3::NEG_Z;
                let length = self.panels.hit(pose.position, dir).map_or(POINTER_LENGTH, |hit| hit.distance);
                draw::pointer_boxes(hand, pose.position, pose.position + dir * length, &mut self.boxes);
            }
        }
        if !loading {
            comfort::vignette_boxes(&head, control.vignette, &mut self.boxes_under);
        }
    }

    /// Makes the GPU objects (once the GPU is ready; nothing is drawn without it).
    pub fn init_gpu(&mut self, gpu: &Gpu<'_>) {
        self.renderer = Some(InterfaceRenderer::new(gpu));
    }

    /// Records the interface's pass for both eyes over what the application rendered:
    /// `size` is the eye textures' size, `viewport` this frame's part of them, `views` the
    /// eye texture views. Nothing (`None`) when there is nothing to draw.
    pub fn render(&mut self, gpu: &Gpu<'_>, size: (u32, u32), viewport: (u32, u32), views: [&wgpu::TextureView; 2], eyes: &[EyeView; 2]) -> Option<wgpu::CommandBuffer> {
        self.render_marked(gpu, size, viewport, views, eyes, None)
    }

    /// [`render`](Self::render), with the interface pass marked for a stage timer
    /// ([`crate::app::INTERFACE_STAGE`] before it, [`crate::app::IDLE_STAGE`] after it).
    pub fn render_marked(&mut self, gpu: &Gpu<'_>, size: (u32, u32), viewport: (u32, u32), views: [&wgpu::TextureView; 2], eyes: &[EyeView; 2], marks: Option<&dyn crate::app::PassMarks>) -> Option<wgpu::CommandBuffer> {
        let renderer = self.renderer.as_mut()?;
        let cover = self.loading.as_ref().map(|l| [l.color[0], l.color[1], l.color[2], l.cover.clamp(0.0, 1.0)]).unwrap_or([0.0; 4]);
        renderer.render(gpu, &mut self.panels, [&self.boxes_under, &self.boxes], self.fade, cover, size, viewport, views, eyes, marks)
    }
}

/// Both controllers' world poses (those with a pose: parked or ready).
fn world_hands(input: &FrameInput, control: &Control) -> [Option<Pose>; 2] {
    [0, 1].map(|i| {
        let h = &input.hands[i];
        h.pose_room.filter(|_| matches!(h.status, HandStatus::Parked | HandStatus::Ready)).map(|p| control.space.pose_to_world(&p))
    })
}

/// The interface's GPU side: box renderers for its boxes under and over the fade (only them:
/// no sky or ground), the fade, a panel renderer, and a depth buffer of its own.
struct InterfaceRenderer {
    boxes_under: BoxRenderer,
    boxes: BoxRenderer,
    fade: FadeOverlay,
    /// The loading display's field (the same full-screen colour as the fade, over it).
    cover: FadeOverlay,
    panels: PanelRenderer,
    depth: Option<((u32, u32), wgpu::TextureView)>,
}

/// A colour over the whole view: one full-screen triangle, alpha-blended (the colour linear;
/// the sRGB eye texture encodes it), depth ignored.
struct FadeOverlay {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

const FADE_SHADER: &str = "struct Fade { color: vec4<f32> };\n@group(0) @binding(0) var<uniform> fade: Fade;\n@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {\n    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - vec2<f32>(1.0);\n    return vec4<f32>(xy, 0.0, 1.0);\n}\n@fragment fn fs() -> @location(0) vec4<f32> { return fade.color; }\n";

impl FadeOverlay {
    fn new(gpu: &Gpu<'_>) -> Self {
        let device = gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("codebrix-hmd-runtime fade"), source: wgpu::ShaderSource::Wgsl(FADE_SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("codebrix-hmd-runtime fade"),
            entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-runtime fade"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("codebrix-hmd-runtime fade"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("codebrix-hmd-runtime fade"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("codebrix-hmd-runtime fade"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: Some(false), depth_compare: Some(wgpu::CompareFunction::Always), stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: gpu.eye_format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        FadeOverlay { pipeline, uniform, group }
    }
}

impl InterfaceRenderer {
    fn new(gpu: &Gpu<'_>) -> Self {
        let make = || {
            let mut boxes = BoxRenderer::new(gpu);
            // No fog on the interface (the controllers are within reach anyway) and no fade.
            boxes.environment = Environment { fog_max: 0.0, ..Environment::default() };
            boxes
        };
        Self { boxes_under: make(), boxes: make(), fade: FadeOverlay::new(gpu), cover: FadeOverlay::new(gpu), panels: PanelRenderer::new(gpu, Some(DEPTH_FORMAT)), depth: None }
    }

    #[allow(clippy::too_many_arguments)]
    fn render(
        &mut self,
        gpu: &Gpu<'_>,
        panels: &mut Panels,
        lists: [&[Instance]; 2],
        fade: [f32; 4],
        cover: [f32; 4],
        size: (u32, u32),
        viewport: (u32, u32),
        views: [&wgpu::TextureView; 2],
        eyes: &[EyeView; 2],
        marks: Option<&dyn crate::app::PassMarks>,
    ) -> Option<wgpu::CommandBuffer> {
        // Uploads happen even when nothing is shown (a hidden panel's new picture).
        self.panels.prepare(gpu, panels, eyes);
        let [under, boxes] = lists;
        let faded = fade[3] > 0.0;
        let covered = cover[3] > 0.0;
        if under.is_empty() && boxes.is_empty() && !faded && !covered && panels.shown().next().is_none() {
            return None;
        }
        for (on, overlay, c) in [(faded, &self.fade, fade), (covered, &self.cover, cover)] {
            if on {
                let bytes: Vec<u8> = [c[0], c[1], c[2], c[3].clamp(0.0, 1.0)].iter().flat_map(|f| f.to_le_bytes()).collect();
                gpu.queue.write_buffer(&overlay.uniform, 0, &bytes);
            }
        }
        if self.depth.as_ref().is_none_or(|(s, _)| *s != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("codebrix-hmd-runtime interface depth"),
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
        self.boxes.set_dynamic(gpu, boxes);
        self.boxes.prepare(gpu, viewport, eyes);
        if !under.is_empty() {
            self.boxes_under.set_dynamic(gpu, under);
            self.boxes_under.prepare(gpu, viewport, eyes);
        }
        let depth = &self.depth.as_ref().expect("made above").1;
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-runtime interface") });
        if let Some(m) = marks {
            m.mark(&mut encoder, crate::app::INTERFACE_STAGE);
        }
        for (i, view) in views.into_iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if i == 0 { "codebrix-hmd-runtime interface left eye" } else { "codebrix-hmd-runtime interface right eye" }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, viewport.0 as f32, viewport.1 as f32, 0.0, 1.0);
            if !under.is_empty() {
                self.boxes_under.draw_boxes(&mut pass, i);
            }
            if faded {
                pass.set_pipeline(&self.fade.pipeline);
                pass.set_bind_group(0, &self.fade.group, &[]);
                pass.draw(0..3, 0..1);
            }
            if covered {
                pass.set_pipeline(&self.cover.pipeline);
                pass.set_bind_group(0, &self.cover.group, &[]);
                pass.draw(0..3, 0..1);
            }
            if !boxes.is_empty() {
                self.boxes.draw_boxes(&mut pass, i);
            }
            self.panels.draw(&mut pass, i);
        }
        if let Some(m) = marks {
            m.mark(&mut encoder, crate::app::IDLE_STAGE);
        }
        Some(encoder.finish())
    }
}

#[cfg(test)]
mod tests;
