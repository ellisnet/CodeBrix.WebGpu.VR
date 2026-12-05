//! A reusable VR application runtime for the headsets this workspace drives.
//!
//! An application implements [`App`]: [`App::update`] once per frame with a
//! [`FrameInput`] (the head and both controllers in room coordinates, the menu button's
//! taps and holds, events) and a [`Control`] (the [`PlaySpace`] it moves through its world,
//! quit and recentre requests), then [`App::render`] for the two eye views. The runtime
//! does the rest:
//!
//! * **on the headset** ([`run_headset`]): opens the display (lease, mode, lens correction,
//!   late-latched reprojection), starts head tracking (position with the cameras when they
//!   can be started, rotation only otherwise), the controllers ([`controllers`]: found over
//!   Bluetooth, parked until a tap of their menu button aligns them (with LED tracking on,
//!   only a tap the cameras confirm: the menu button alignment rule of
//!   `codebrix_hmd_tracking::controllers`), positions from their LEDs when the application
//!   asks for it), recentres on start, when both controllers' Windows buttons are pressed
//!   together, when the headset is put on (unless switched off) and when the application
//!   asks (keeping the world where it was and re-calibrating the floor), hands
//!   the headset's volume buttons to the application as events, smooths the eye
//!   separation, keeps a watchdog, prints status lines every second and a summary at the
//!   end;
//! * **offscreen** ([`run_offscreen`]): the same application code without the headset,
//!   driven by a scripted [`Driver`] on simulated time, rendering into offscreen textures
//!   and saving PNG frames, optionally timing every frame's eye passes on the GPU.
//!
//! In both, the eye resolution is a fixed render scale or a dynamic one that holds a GPU
//! time ([`scale`]), and the runtime runs and draws its own interface over the
//! application's picture ([`activation`]): the controllers drawn as boxes with their L and
//! R plates, the ACTIVATION FLOW of parked controllers (bouncing arrows, camera ghosts, the
//! ready cue, refusal hints and connection-lost messages on a large central plate,
//! REALIGN), and the hold-MENU MENU ([`menu`]) with the application's own entries. Every
//! application gets them; it chooses what is shown ([`Control::activation`],
//! [`Control::menu`]) and hears about it through [`RuntimeEvent`]s.
//!
//! Also here: the shared settings file ([`settings`]) and the standard command-line flags
//! ([`RuntimeArgs`]), thumbstick locomotion ([`Locomotion`]) with a walk area
//! ([`WalkArea`]: bounds, round obstacles, a grid of blocked cells), a box renderer with sky,
//! ground and fog ([`boxes`]), bitmap panels ([`panels`]: RGBA pictures shown in the
//! world, in front of the head, lazily following the gaze or on a controller, with ray
//! hits) and drawing into them
//! ([`canvas`]: large bold text, rectangles, rings), and a PNG writer ([`png`]).
//!
//! # Where it sits
//!
//! Below it: `codebrix-hmd-tracking` (the head tracker, the controllers' manager and their
//! LED tracking, each on threads of its own), `codebrix-hmd-display` (the panel: output
//! lease, lens correction, present) and `codebrix-hmd-profile` (what the headset model is).
//! Above it: the session layer (`codebrix-hmd-session`), whose runtime application
//! implements [`App`] and runs [`run_headset`] on a render thread, or steps an offscreen
//! runner for a headless session; and the maintainer tools. Nothing here is specific to one
//! headset model: the model's facts come from its profile and its calibration.
//!
//! # Reading order
//!
//! 1. [`app`]: the contract between the runtime and an application.
//! 2. [`live`]: the headset frame loop (threads, the order of one frame, how late the pose
//!    is sampled, the watchdog); [`scale`]: the dynamic render scale.
//! 3. [`input`] and [`controllers`]: what the application gets each frame, the menu
//!    button's tap/hold detector and the recentre chord, the controllers as the runtime
//!    uses them.
//! 4. [`playspace`]: room to world, the altitude, locomotion and the walk area.
//! 5. [`activation`] and [`menu`]: the runtime's own interface; [`panels`], [`boxes`],
//!    [`canvas`], [`text`] and [`lettering`] draw it (and serve applications).
//! 6. [`offscreen`]: the same application code on simulated time without the headset.
//! 7. [`args`], [`settings`], [`record`], [`session_log`], [`stats`], [`png`]: options,
//!    recording and output.

#![warn(missing_docs)]

pub mod activation;
pub mod app;
pub mod args;
pub mod boxes;
pub mod canvas;
pub mod controllers;
pub mod input;
pub mod lettering;
pub mod live;
pub mod menu;
pub mod offscreen;
pub mod panels;
pub mod playspace;
pub mod png;
pub mod record;
pub mod scale;
pub mod session_log;
pub mod settings;
pub mod stats;
pub mod text;

pub use app::{App, Control, EyeTargets, EyeView, Gpu, PassMarks, eye_views, optics_eye_views};
pub use args::{Origin, RUNTIME_USAGE, RuntimeArgs};
pub use activation::{ActivationSettings, Interface};
pub use activation::loading::LoadingDisplay;
pub use lettering::{Lettering, LetteringRef};
pub use menu::{MenuEntry, MenuSetup};
pub use input::{ControllerUse, FrameInput, HandInput, HandStatus, MenuButton, MenuSignal, RecentreChord, RuntimeEvent, inputs_only};
pub use live::run_headset;
pub use offscreen::{Driver, FrameRecord, GpuSummary, OffscreenOptions, OffscreenReport, ScriptedFrame, ScriptedHand, Step, run_offscreen};
pub use scale::{DynamicScale, RenderScale, ScaleController};
pub use panels::{Anchor, PanelHit, PanelId, PanelLayer, PanelPlacement, PanelRenderer, Panels, PixelRect, RgbaImage};
pub use playspace::{Locomotion, LocomotionSettings, LocomotionStep, PlaySpace, WalkArea, WalkBounds, WalkCollider, WalkGrid};
pub use stats::TimeStats;

pub use codebrix_hmd_core;
pub use codebrix_hmd_display::wgpu;
