//! The session layer behind `libcodebrix_hmd.so`'s C interface: the retained scene an
//! application describes from another language (C# through CodeBrix.WebGpu.VR.Core),
//! applied by the VR runtime's frame loop. `crates/codebrix-hmd` is only the C interface
//! over this crate (`extern "C"` functions, structs, panics caught, the last error).
//!
//! "C# describes, Rust renders": the application never runs on the frame path. Its calls
//! become [`commands`] (validated and copied on the calling thread, grouped into atomic
//! batches), the frame loop applies them between frames, and everything goes back to the
//! application as data it reads when it wants: the published [`frame`] snapshot (one per
//! display frame), the [`events`] queue and the [`stats`] block. No call ever comes back
//! into the application, from any thread. A slow or paused application (a garbage
//! collection, a loading hitch) costs a late update, never a missed refresh.
//!
//! # Where it sits, and the threads
//!
//! Device to picture: the runtime (`codebrix_hmd_runtime`) owns the headset - its display,
//! the head tracking, the controllers, the activation flow, the menu, the watchdog - and runs
//! the frame loop; this crate is the APPLICATION that loop drives ([`app::SessionApp`]
//! implements `codebrix_hmd_runtime::App`); `crates/codebrix-hmd` puts it behind C. Three
//! kinds of thread meet here:
//!
//! * the APPLICATION's threads (any number, any of them): every [`session::Session`] method.
//!   They validate, copy, allocate handles and queue commands; read the published frame, the
//!   statistics and the tables the frame loop left; drain the events. Textures and drawing
//!   descriptions are prepared on them too, so that the frame loop only adds the result.
//! * the FRAME LOOP's thread: a live session's render thread (named `hmd-session`, one per
//!   process, paced by the display's refresh), or, headless, the thread calling
//!   [`session::Session::step`]. Once a frame it applies the committed batches, updates,
//!   publishes, records the rendering; it never waits for an application thread.
//! * the runtime's own threads behind the loop (sensor reading, tracking, controllers): they
//!   are the runtime's business; what they produce reaches this crate through the frame loop's
//!   `FrameInput`, and the runtime's text lines through the line sink a live session installs
//!   at open (each line a `Log` event; the event queue may be pushed from any thread).
//!
//! # Modules in reading order
//!
//! * [`session`]: a LIVE session on the headset its profile describes (the runtime's frame
//!   loop on a render thread of its own), or a HEADLESS one (no device; [`session::Session::step`]
//!   runs one simulated frame with a scripted head and controllers, with a GPU rendering
//!   offscreen or without any GPU for logic tests); the state the threads share;
//! * [`options`]: how a session opens and the settings that change while it runs;
//! * [`handles`]: 64-bit handles (kind, generation, slot) allocated synchronously;
//! * [`commands`]: the command queue and its atomic batches, and the frame's apply budget;
//! * [`app`]: [`app::SessionApp`], the runtime application: what one frame's update does and
//!   in what order (commands, events, locomotion inside the walk area, the loading state,
//!   panels, the published frame), and how the eyes are drawn;
//! * [`frame`], [`events`], [`stats`]: the three ways back to the application;
//! * [`loading`]: the loading state (a calm loading display while the application loads at full
//!   speed, readiness, warming what stalls on first use, the fades);
//! * [`pass_timer`]: the GPU time of each stage of a frame (the statistics' `pass_ms`);
//! * [`scene`] (with its effects in `scene_effects.rs`): the application's 3D scene (textures,
//!   meshes, lit materials, models from CBMD blobs, instances, levels of detail, native
//!   animation, lighting, sky, fog, fade, ground, quality) drawn by `codebrix_hmd_graphics::Scene`
//!   on the runtime's device, for both eyes, with the application's panels in the same passes;
//!   the runtime then draws its own interface over it, and the display corrects for the lenses;
//! * [`fonts`]: process-wide fonts made from bytes (and the built-in dot font), and the
//!   pictures of text that text panels and text textures show;
//! * [`lettering`]: the application's font for the library's own text (plate, hints, menu,
//!   loading line);
//! * [`drawings`]: 2D drawings (`codebrix_hmd_animation`) committed as descriptions, with native
//!   clocks, drawn into the textures of the panels that show them only when they changed;
//! * [`drawing_services`]: the drawings' fonts and resources (process-wide) and the synchronous
//!   services of the 2D contract (text, geometry, renders, maps, SVG and Lottie facts).
//!
//! The runtime itself draws the controllers, the activation flow and the hold-MENU menu
//! (`codebrix_hmd_runtime::activation`); a session configures them and reports what
//! happens as events. Nothing in this crate is specific to one headset model: the headset
//! profile (JSON, `specs/headset-profile-schema.md`) given at open describes the device.

// The shared state holds the GPU device and queue: proving it Sync needs deeper trait checks.
#![recursion_limit = "256"]
#![warn(missing_docs)]

pub mod app;
pub mod commands;
pub mod drawing_services;
pub mod drawings;
pub mod events;
pub mod fonts;
pub mod frame;
pub mod handles;
pub mod lettering;
pub mod loading;
pub mod options;
pub mod pass_timer;
pub mod scene;
pub mod session;
pub mod stats;

pub use commands::{Command, LocomotionConfig};
pub use events::{Event, EventKind};
pub use frame::{FrameSnapshot, HandSnapshot};
pub use handles::{Handle, HandleKind};
pub use loading::{LoadingCommand, LoadingOptions, LoadingPhase, LoadingReport};
pub use options::{HeadlessOptics, HeadlessOptions, RuntimeSettings, SessionOptions};
pub use scene::{AnimOp, AnimStateOut, InstanceAnchor, PoseOut, SceneCommand};
pub use session::{ErrorKind, Session, SessionError, SessionInfo, SessionResult, SessionState};
pub use stats::Statistics;

pub use codebrix_hmd_animation;
pub use codebrix_hmd_display;
pub use codebrix_hmd_gpu;
pub use codebrix_hmd_graphics;
pub use codebrix_hmd_profile;
pub use codebrix_hmd_runtime;
