//! Sessions: a live one on the headset (its frame loop on a render thread of its own) or a
//! headless one (no device; each [`Session::step`] runs one simulated frame on the calling
//! thread, with or without a GPU).
//!
//! # Threads and lifetimes
//!
//! Every method may be called from any thread. Commands from one thread keep their order;
//! a batch belongs to the thread that opened it. A live session's frame loop never waits
//! for a caller and never calls back into one: everything goes back through the published
//! frame, the statistics block and the event queue. One LIVE session may be open per
//! process (one headset; the runtime's log lines go to it); headless sessions are not
//! limited. [`Session::close`] ends the session cleanly (a live one: display closed,
//! tracking stopped, devices released, then its thread joined) and is idempotent; after it,
//! every call that needs the session's devices or frame loop is a wrong-state error.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_runtime::offscreen::{OffscreenOptions, OffscreenRunner, ScriptedFrame};
use codebrix_hmd_runtime::{Control, PanelPlacement, RenderScale, run_headset};

use crate::app::SessionApp;
use crate::commands::{Command, CommandQueue, QueueError};
use crate::events::{Event, EventKind, EventQueue, level};
use crate::frame::{FramePublisher, FrameSnapshot};
use crate::handles::{Handle, HandleKind, HandleTable};
use crate::options::{HeadlessOptics, HeadlessOptions, RuntimeSettings, SessionOptions};
use crate::stats::Statistics;

/// How long opening a live session may take (CHOSEN, with room to spare: the runtime makes up
/// to five attempts 3 s apart to open a busy headset, then the display takes a few seconds to
/// come up, its first present included, which sets the output's mode).
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(90);

/// What kind of failure (each is one status code of the C interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// An argument is out of range or malformed.
    InvalidArgument,
    /// A handle is 0, stale (destroyed) or of the wrong kind.
    InvalidHandle,
    /// The call does not fit the session's state (closed, live-only, headless-only).
    WrongState,
    /// Something named does not exist.
    NotFound,
    /// The headset, its cameras, its controllers or its display.
    Device,
    /// The headset profile.
    Profile,
    /// The GPU.
    Gpu,
    /// This build cannot do it.
    Unsupported,
    /// The command queue is full and nothing drains it.
    QueueFull,
    /// A bug.
    Internal,
}

/// A failure with its explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionError {
    /// The kind.
    pub kind: ErrorKind,
    /// Why, for people.
    pub message: String,
}

impl SessionError {
    /// A failure of `kind`.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SessionError {}

/// Shorthand.
pub type SessionResult<T> = Result<T, SessionError>;

/// The session's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum SessionState {
    /// Opening.
    Starting = 0,
    /// Running frames.
    Running = 1,
    /// Closing down.
    Stopping = 2,
    /// Ended by a failure (the reason says why); close it to release it.
    Failed = 3,
    /// Closed.
    Closed = 4,
}

/// Facts about a session (`cbhmd_session_info`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionInfo {
    /// The headset's name (the profile's `name`).
    pub headset_name: String,
    /// The profile's id.
    pub profile_name: String,
    /// The GPU's name (empty when unknown or without a GPU).
    pub gpu_name: String,
    /// The panel mode: width, height (pixels) and refresh rate (Hz; 0 unknown).
    pub display: (u32, u32, f32),
    /// The eye textures' size (0 x 0 before the first rendered frame or without a GPU).
    pub eye_texture: (u32, u32),
    /// The last frame drew both eyes in one pass (multiview).
    pub multiview: bool,
    /// A headless session.
    pub headless: bool,
}

/// What the frame loop and the callers share.
pub struct Shared {
    /// The command queue.
    pub queue: CommandQueue,
    /// The handles.
    pub handles: HandleTable,
    /// The event queue.
    pub events: EventQueue,
    /// The published frames.
    pub frames: FramePublisher,
    /// The statistics block.
    pub stats: Mutex<Statistics>,
    /// A headless session.
    pub headless: bool,
    state: Mutex<(SessionState, String)>,
    settings: Mutex<RuntimeSettings>,
    info: Mutex<SessionInfo>,
    ready: Mutex<HashSet<Handle>>,
    failed: Mutex<HashSet<Handle>>,
    /// What the frame loop publishes for synchronous reads (animation states, poses, bounds,
    /// the scene's statistics).
    pub tables: Mutex<crate::scene::Tables>,
    quit: AtomicBool,
    clock_frame: AtomicU64,
    clock_time: AtomicU64,
    /// The scene's device and queue once the GPU is up: textures are made on the calling
    /// thread with them (their mip chains and uploads never cost the render thread).
    gpu: Mutex<Option<(codebrix_hmd_graphics::wgpu::Device, codebrix_hmd_graphics::wgpu::Queue)>>,
    /// A ray cast was asked for: the frame loop publishes the ray table from then on.
    pub ray_wanted: AtomicBool,
    /// What ray casts are answered against (the last frame's panels and instances).
    pub rays: Mutex<RayTable>,
    /// The 2D drawings' clocks as the last frame left them.
    pub drawing_clocks: Mutex<std::collections::HashMap<Handle, crate::drawings::ClockOut>>,
    /// What each panel's stereo shift was last drawn with (published by the frame loop).
    pub stereo_states: Mutex<std::collections::HashMap<Handle, crate::drawings::StereoState>>,
    /// The loading state as the last frame left it.
    pub loading: Mutex<crate::loading::LoadingReport>,
}

/// What a ray can hit, as the last frame drew it.
#[derive(Debug, Default, Clone)]
pub struct RayTable {
    /// Shown panels: handle, world pose, size (metres), picture size (pixels).
    pub panels: Vec<(Handle, codebrix_hmd_runtime::codebrix_hmd_core::Pose, codebrix_hmd_graphics::glam::Vec2, (u32, u32))>,
    /// Visible instances' world bounds: handle (a model instance, mesh instance, or the first
    /// level's instance of a level of detail), min, max.
    pub instances: Vec<(Handle, codebrix_hmd_graphics::glam::Vec3, codebrix_hmd_graphics::glam::Vec3)>,
}

/// A ray's nearest hit ([`Session::ray_cast`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHitOut {
    /// 1 panel, 2 instance.
    pub kind: u32,
    /// What was hit.
    pub handle: Handle,
    /// A panel's pixel (x right, y down).
    pub pixel: codebrix_hmd_graphics::glam::Vec2,
    /// Where (world).
    pub point: codebrix_hmd_graphics::glam::Vec3,
    /// Metres along the ray.
    pub distance: f32,
}

impl Shared {
    fn new(queue_bytes: u64, headless: bool, settings: RuntimeSettings, info: SessionInfo) -> Self {
        Self {
            queue: CommandQueue::new(queue_bytes, !headless),
            handles: HandleTable::default(),
            events: EventQueue::default(),
            frames: FramePublisher::default(),
            stats: Mutex::new(Statistics::default()),
            headless,
            state: Mutex::new((SessionState::Starting, String::new())),
            settings: Mutex::new(settings),
            info: Mutex::new(info),
            ready: Mutex::new(HashSet::new()),
            failed: Mutex::new(HashSet::new()),
            tables: Mutex::new(crate::scene::Tables::default()),
            quit: AtomicBool::new(false),
            clock_frame: AtomicU64::new(0),
            clock_time: AtomicU64::new(0),
            gpu: Mutex::new(None),
            ray_wanted: AtomicBool::new(false),
            rays: Mutex::new(RayTable::default()),
            drawing_clocks: Mutex::new(std::collections::HashMap::new()),
            stereo_states: Mutex::new(std::collections::HashMap::new()),
            loading: Mutex::new(crate::loading::LoadingReport::default()),
        }
    }

    /// The frame loop: the GPU is up (its name, device and queue).
    pub fn set_gpu(&self, name: &str, device: codebrix_hmd_graphics::wgpu::Device, queue: codebrix_hmd_graphics::wgpu::Queue) {
        *self.gpu.lock().unwrap_or_else(|e| e.into_inner()) = Some((device, queue));
        let mut info = self.info.lock().unwrap_or_else(|e| e.into_inner());
        if info.gpu_name.is_empty() {
            info.gpu_name = name.to_string();
        }
    }

    /// The frame loop: what the last frame was drawn into (eye texture size) and how.
    pub fn set_render_info(&self, eye_texture: (u32, u32), multiview: bool) {
        let mut info = self.info.lock().unwrap_or_else(|e| e.into_inner());
        info.eye_texture = eye_texture;
        info.multiview = multiview;
    }

    /// The scene's device and queue (None before the GPU is up, or without one).
    pub fn gpu(&self) -> Option<(codebrix_hmd_graphics::wgpu::Device, codebrix_hmd_graphics::wgpu::Queue)> {
        self.gpu.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The frame loop: the current frame and its time (for events made elsewhere).
    pub fn set_clock(&self, frame: u64, time: f64) {
        self.clock_frame.store(frame, Ordering::Relaxed);
        self.clock_time.store(time.to_bits(), Ordering::Relaxed);
    }

    /// The current frame and time.
    pub fn clock(&self) -> (u64, f64) {
        (self.clock_frame.load(Ordering::Relaxed), f64::from_bits(self.clock_time.load(Ordering::Relaxed)))
    }

    /// A `Log` event.
    pub fn log(&self, level: i32, frame: u64, time: f64, text: &str) {
        self.events.push(Event { i0: level, ..Event::new(EventKind::Log, frame, time) }.text(text));
    }

    /// Whether the session was asked to end.
    pub fn quit_requested(&self) -> bool {
        self.quit.load(Ordering::Relaxed)
    }

    /// The frame loop: a resource has its content (`ResourceReady` sent the first time).
    pub fn mark_ready(&self, h: Handle) {
        if self.ready.lock().unwrap_or_else(|e| e.into_inner()).insert(h) {
            let (frame, time) = self.clock();
            self.events.push(Event { handle: h.0, ..Event::new(EventKind::ResourceReady, frame, time) });
        }
    }

    /// The frame loop: a resource could not be made (`ResourceFailed` with the reason, once).
    pub fn mark_failed(&self, h: Handle, why: &str) {
        if self.failed.lock().unwrap_or_else(|e| e.into_inner()).insert(h) {
            let (frame, time) = self.clock();
            self.events.push(Event { handle: h.0, ..Event::new(EventKind::ResourceFailed, frame, time) }.text(why));
        }
    }

    fn set_state(&self, state: SessionState, reason: &str) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = (state, reason.to_string());
    }

    fn state(&self) -> (SessionState, String) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A headless session's frame loop, run by [`Session::step`].
struct Headless {
    runner: OffscreenRunner,
    app: SessionApp,
    control: Control,
}

enum Kind {
    Live(Mutex<Option<JoinHandle<()>>>),
    Headless(Mutex<Option<Headless>>),
}

/// Whether a live session is open in this process.
static LIVE_OPEN: AtomicBool = AtomicBool::new(false);

/// A VR session (see the [module documentation](self)).
pub struct Session {
    shared: Arc<Shared>,
    kind: Kind,
}

fn parse_profile(text: &str) -> SessionResult<Arc<HeadsetProfile>> {
    HeadsetProfile::parse_shared(text).map_err(|e| SessionError::new(ErrorKind::Profile, format!("the headset profile is not valid: {e}")))
}

fn queue_error(e: QueueError) -> SessionError {
    match e {
        QueueError::QueueFull => SessionError::new(ErrorKind::QueueFull, "the command queue is full: step the headless session to apply what is queued"),
        QueueError::Closed => SessionError::new(ErrorKind::WrongState, "the session is closed"),
    }
}

impl Session {
    /// Opens the headset `profile_text` describes (a live session); returns once the
    /// display is up and tracking has started, or with the reason it could not.
    pub fn open(options: SessionOptions, profile_text: &str) -> SessionResult<Session> {
        options.validate().map_err(|m| SessionError::new(ErrorKind::InvalidArgument, m))?;
        let profile = parse_profile(profile_text)?;
        if LIVE_OPEN.swap(true, Ordering::SeqCst) {
            return Err(SessionError::new(ErrorKind::WrongState, "a live session is already open in this process (one headset per process)"));
        }
        let native = profile.display.native_mode;
        let mode = options.mode.clone();
        let info = SessionInfo {
            headset_name: profile.name.clone(),
            profile_name: profile.id.clone(),
            gpu_name: String::new(),
            display: match &mode {
                Some(m) => (m.width, m.height, m.refresh_hz.unwrap_or(0.0) as f32),
                None => (native.width, native.height, native.refresh_hz.unwrap_or(0.0) as f32),
            },
            eye_texture: (0, 0),
            multiview: false,
            headless: false,
        };
        let shared = Arc::new(Shared::new(options.queue_bytes, false, options.settings, info));
        // The application's font for the library's own text first, so the first frame (and the
        // loading display's line) is drawn in it.
        if let Some(font) = options.interface_font.clone() {
            shared.queue.push(Command::InterfaceFont(Some(font))).map_err(queue_error)?;
        }
        if let Some(l) = options.loading_at_start.clone() {
            shared.queue.push(Command::Loading(crate::loading::LoadingCommand::Begin(l))).map_err(queue_error)?;
        }
        if let Some(dir) = &options.output_folder
            && let Err(in_use) = codebrix_hmd_runtime::codebrix_hmd_core::set_captures_dir(dir.clone())
            && in_use != *dir
        {
            shared.log(level::WARNING, 0, 0.0, &format!("output folder: {} was already in use in this process; it stays", in_use.display()));
        }
        // The runtime's own lines (start-up, status once a second, summary) become Log
        // events; they are not printed (the application decides).
        let weak: Weak<Shared> = Arc::downgrade(&shared);
        codebrix_hmd_runtime::session_log::set_line_sink(
            Some(Arc::new(move |line: &str| {
                if let Some(s) = weak.upgrade() {
                    let (frame, time) = s.clock();
                    s.log(level::INFO, frame, time, line);
                }
            })),
            false,
        );
        let args = options.runtime_args();
        let (started_tx, started_rx) = mpsc::channel::<Result<(), String>>();
        let thread_shared = Arc::clone(&shared);
        let eye_height = options.calibrated_eye_height;
        let controller_use = options.controller_use;
        let render = crate::app::RenderOptions { msaa: u32::from(options.msaa), max_anisotropy: u16::from(options.max_anisotropy), multiview: options.settings.multiview };
        let thread = std::thread::Builder::new()
            .name("hmd-session".into())
            .spawn(move || {
                let tx = started_tx.clone();
                let ready = Arc::clone(&thread_shared);
                let mut app = SessionApp::new(
                    Arc::clone(&thread_shared),
                    render,
                    Some(Box::new(move |_gpu: Option<String>| {
                        ready.set_state(SessionState::Running, "");
                        let _ = tx.send(Ok(()));
                    })),
                );
                let result = run_headset(&mut app, &args, control_for(eye_height, controller_use), profile);
                let (frame, time) = thread_shared.clock();
                match result {
                    Ok(()) => {
                        if !thread_shared.quit_requested() {
                            thread_shared.set_state(SessionState::Failed, "the frame loop ended");
                            thread_shared.events.push(Event::new(EventKind::Stopping, frame, time).text("the frame loop ended"));
                        }
                    }
                    Err(e) => {
                        let reason = e.to_string();
                        if thread_shared.state().0 == SessionState::Starting {
                            let _ = started_tx.send(Err(reason.clone()));
                        }
                        thread_shared.set_state(SessionState::Failed, &reason);
                        thread_shared.events.push(Event::new(EventKind::Stopping, frame, time).text(&reason));
                    }
                }
            })
            .map_err(|e| {
                LIVE_OPEN.store(false, Ordering::SeqCst);
                SessionError::new(ErrorKind::Internal, format!("the render thread could not start: {e}"))
            })?;
        let session = Session { shared, kind: Kind::Live(Mutex::new(Some(thread))) };
        match started_rx.recv_timeout(OPEN_TIMEOUT) {
            Ok(Ok(())) => Ok(session),
            Ok(Err(reason)) => {
                let _ = session.close();
                Err(SessionError::new(ErrorKind::Device, format!("the headset could not be opened: {reason}")))
            }
            Err(_) => {
                let _ = session.close();
                Err(SessionError::new(ErrorKind::Device, format!("the headset did not start within {} s", OPEN_TIMEOUT.as_secs())))
            }
        }
    }

    /// Opens a headless session: nothing of a headset is opened; frames run on
    /// [`step`](Self::step). `profile_text` `None`: the built-in synthetic headset.
    pub fn open_headless(options: HeadlessOptions, profile_text: Option<&str>) -> SessionResult<Session> {
        options.validate().map_err(|m| SessionError::new(ErrorKind::InvalidArgument, m))?;
        let profile = match profile_text {
            Some(text) => parse_profile(text)?,
            None => codebrix_hmd_record::synthetic::profile(),
        };
        let native = profile.display.native_mode;
        let info = SessionInfo {
            headset_name: profile.name.clone(),
            profile_name: profile.id.clone(),
            gpu_name: String::new(),
            display: (native.width, native.height, native.refresh_hz.unwrap_or(options.frame_rate) as f32),
            eye_texture: (0, 0),
            multiview: false,
            headless: true,
        };
        let shared = Arc::new(Shared::new(options.base.queue_bytes, true, options.base.settings, info));
        // The application's font for the library's own text first, so the first frame (and the
        // loading display's line) is drawn in it.
        if let Some(font) = options.base.interface_font.clone() {
            shared.queue.push(Command::InterfaceFont(Some(font))).map_err(queue_error)?;
        }
        if let Some(l) = options.base.loading_at_start.clone() {
            shared.queue.push(Command::Loading(crate::loading::LoadingCommand::Begin(l))).map_err(queue_error)?;
        }
        let offscreen = OffscreenOptions {
            profile: Some(profile),
            synthetic_optics: options.optics == HeadlessOptics::Synthetic,
            recentre_on_put_on: options.base.settings.recentre_on_put_on,
            dir: None,
            gpu: options.gpu,
            eye_size: options.eye_size,
            scale: RenderScale::Fixed(options.render_scale),
            gpu_timing: options.gpu_timing,
            frame_rate: options.frame_rate,
            render_every: 1,
            max_seconds: f64::MAX,
            verbose: false,
            // Never block an application's headless run on the maintainers' live-test marker.
            wait_for_live_tests: false,
        };
        let render = crate::app::RenderOptions { msaa: u32::from(options.base.msaa), max_anisotropy: u16::from(options.base.max_anisotropy), multiview: options.base.settings.multiview };
        let mut app = SessionApp::new(Arc::clone(&shared), render, None);
        let runner = OffscreenRunner::new(&mut app, &offscreen).map_err(|e| {
            let kind = if e.starts_with("no GPU") || e.starts_with("GPU device") { ErrorKind::Gpu } else { ErrorKind::Profile };
            SessionError::new(kind, format!("the headless session could not start: {e}"))
        })?;
        {
            let mut info = shared.info.lock().unwrap_or_else(|e| e.into_inner());
            info.gpu_name = runner.gpu_name().unwrap_or_default().to_string();
            if options.gpu {
                info.eye_texture = runner.eye_texture_size();
            }
        }
        shared.set_state(SessionState::Running, "");
        let control = control_for(options.base.calibrated_eye_height, options.base.controller_use);
        Ok(Session { shared, kind: Kind::Headless(Mutex::new(Some(Headless { runner, app, control }))) })
    }

    /// The shared state (for the C interface's direct reads).
    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Whether this is a headless session.
    pub fn is_headless(&self) -> bool {
        self.shared.headless
    }

    /// Ends the session cleanly (idempotent). Every handle becomes invalid.
    pub fn close(&self) -> SessionResult<()> {
        match &self.kind {
            Kind::Live(thread) => {
                let handle = thread.lock().unwrap_or_else(|e| e.into_inner()).take();
                let Some(handle) = handle else { return Ok(()) };
                if self.shared.state().0 != SessionState::Failed {
                    self.shared.set_state(SessionState::Stopping, "");
                }
                self.shared.quit.store(true, Ordering::SeqCst);
                self.shared.queue.close();
                let joined = handle.join();
                codebrix_hmd_runtime::session_log::set_line_sink(None, true);
                LIVE_OPEN.store(false, Ordering::SeqCst);
                if self.shared.state().0 != SessionState::Failed {
                    self.shared.set_state(SessionState::Closed, "");
                }
                joined.map_err(|_| SessionError::new(ErrorKind::Internal, "the render thread panicked"))
            }
            Kind::Headless(engine) => {
                let engine = engine.lock().unwrap_or_else(|e| e.into_inner()).take();
                self.shared.queue.close();
                if let Some(h) = engine {
                    h.runner.finish();
                }
                self.shared.set_state(SessionState::Closed, "");
                Ok(())
            }
        }
    }

    /// The state and, when failed, why.
    pub fn state(&self) -> (SessionState, String) {
        self.shared.state()
    }

    fn require_open(&self) -> SessionResult<()> {
        match self.shared.state().0 {
            SessionState::Closed | SessionState::Stopping => Err(SessionError::new(ErrorKind::WrongState, "the session is closed")),
            SessionState::Failed => Err(SessionError::new(ErrorKind::WrongState, format!("the session has failed: {}", self.shared.state().1))),
            _ => Ok(()),
        }
    }

    /// Facts about the session.
    pub fn info(&self) -> SessionInfo {
        let mut info = self.shared.info.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Kind::Headless(engine) = &self.kind
            && let Some(h) = engine.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && info.eye_texture == (0, 0)
        {
            info.eye_texture = h.app.eye_texture_size;
        }
        info
    }

    /// The run-time-changeable settings in force.
    pub fn settings(&self) -> RuntimeSettings {
        *self.shared.settings.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the run-time settings (a command); settings this build cannot change while
    /// running are refused ([`RuntimeSettings::unchangeable_difference`]).
    pub fn set_settings(&self, wanted: RuntimeSettings) -> SessionResult<()> {
        self.require_open()?;
        wanted.validate().map_err(|m| SessionError::new(ErrorKind::InvalidArgument, m))?;
        let mut current = self.shared.settings.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(name) = current.unchangeable_difference(&wanted) {
            return Err(SessionError::new(ErrorKind::Unsupported, format!("the {name} is fixed when the session opens; only the eye separation, recentring on put-on and multiview change while it runs")));
        }
        self.shared.queue.push(Command::Settings(wanted)).map_err(queue_error)?;
        *current = wanted;
        Ok(())
    }

    /// Queues a command.
    pub fn command(&self, command: Command) -> SessionResult<()> {
        self.require_open()?;
        self.shared.queue.push(command).map_err(queue_error)
    }

    /// Checks that `h` is a live handle of `kind`.
    pub fn check(&self, h: Handle, kind: HandleKind) -> SessionResult<()> {
        if self.shared.handles.is_live(h, Some(kind)) {
            Ok(())
        } else {
            Err(SessionError::new(ErrorKind::InvalidHandle, format!("handle {:#x} is not a live {kind:?}", h.0)))
        }
    }

    /// Destroys any handle (a command; the handle is invalid at once).
    pub fn destroy(&self, h: Handle) -> SessionResult<()> {
        self.require_open()?;
        if !self.shared.handles.kill(h) {
            return Err(SessionError::new(ErrorKind::InvalidHandle, format!("handle {:#x} is not live", h.0)));
        }
        self.shared.ready.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
        self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()).remove(&h);
        self.shared.queue.push(Command::Destroy(h)).map_err(queue_error)
    }

    /// A resource's state: 0 pending (no content yet), 2 ready, 3 failed.
    pub fn resource_status(&self, h: Handle) -> SessionResult<u32> {
        if !self.shared.handles.is_live(h, None) {
            return Err(SessionError::new(ErrorKind::InvalidHandle, format!("handle {:#x} is not live", h.0)));
        }
        if self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()).contains(&h) {
            return Ok(3);
        }
        Ok(if self.shared.ready.lock().unwrap_or_else(|e| e.into_inner()).contains(&h) { 2 } else { 0 })
    }

    /// Allocates a handle of `kind` and queues the command that makes its object (`make`
    /// gets the new handle). The handle is valid at once; on a queue failure it is released.
    pub fn create(&self, kind: HandleKind, make: impl FnOnce(Handle) -> Command) -> SessionResult<Handle> {
        self.require_open()?;
        let h = self.shared.handles.allocate(kind);
        if let Err(e) = self.shared.queue.push(make(h)) {
            self.shared.handles.kill(h);
            self.shared.handles.release(h);
            return Err(queue_error(e));
        }
        Ok(h)
    }

    /// Allocates `count` handles of `kind` and queues the one command that makes their objects.
    pub fn create_many(&self, kind: HandleKind, count: usize, make: impl FnOnce(Vec<Handle>) -> Command) -> SessionResult<Vec<Handle>> {
        self.require_open()?;
        let handles: Vec<Handle> = (0..count).map(|_| self.shared.handles.allocate(kind)).collect();
        if let Err(e) = self.shared.queue.push(make(handles.clone())) {
            for &h in &handles {
                self.shared.handles.kill(h);
                self.shared.handles.release(h);
            }
            return Err(queue_error(e));
        }
        Ok(handles)
    }

    /// A scene command (see [`crate::scene::SceneCommand`]).
    pub fn scene_command(&self, command: crate::scene::SceneCommand) -> SessionResult<()> {
        self.command(Command::Scene(Box::new(command)))
    }

    /// The published animation states of a model instance and the frame they belong to
    /// (empty before its first animated frame).
    pub fn anim_states(&self, h: Handle) -> SessionResult<(u64, Vec<crate::scene::AnimStateOut>)> {
        self.check(h, HandleKind::ModelInstance)?;
        let t = self.shared.tables.lock().unwrap_or_else(|e| e.into_inner());
        Ok((t.frame, t.anim.get(&h).cloned().unwrap_or_default()))
    }

    /// The published pose of a model instance (`None`: not published yet) and the frame.
    pub fn pose(&self, h: Handle) -> SessionResult<(u64, Option<crate::scene::PoseOut>)> {
        self.check(h, HandleKind::ModelInstance)?;
        let t = self.shared.tables.lock().unwrap_or_else(|e| e.into_inner());
        Ok((t.frame, t.poses.get(&h).cloned()))
    }

    /// What a level-of-detail instance drew in the last frame, and the frame.
    pub fn lod_state(&self, h: Handle) -> SessionResult<(u64, codebrix_hmd_graphics::LodState)> {
        self.check(h, HandleKind::Lod)?;
        let t = self.shared.tables.lock().unwrap_or_else(|e| e.into_inner());
        Ok((t.frame, t.lod.get(&h).copied().unwrap_or_default()))
    }

    /// A particle system's or wave field's state after the last frame (`None`: none yet), and
    /// the frame.
    pub fn effect_state(&self, h: Handle) -> SessionResult<(u64, Option<crate::scene::EffectStateOut>)> {
        if !(self.shared.handles.is_live(h, Some(HandleKind::ParticleSystem)) || self.shared.handles.is_live(h, Some(HandleKind::WaveField))) {
            return Err(SessionError::new(ErrorKind::InvalidHandle, format!("handle {:#x} is not a live particle system or wave field", h.0)));
        }
        let t = self.shared.tables.lock().unwrap_or_else(|e| e.into_inner());
        Ok((t.frame, t.effects.get(&h).copied()))
    }

    /// The sizes an environment was baked at (`None`: not baked yet).
    pub fn environment_info(&self, h: Handle) -> SessionResult<Option<codebrix_hmd_graphics::EnvironmentInfo>> {
        self.check(h, HandleKind::Environment)?;
        Ok(self.shared.tables.lock().unwrap_or_else(|e| e.into_inner()).environments.get(&h).copied())
    }

    /// The nearest panel (`targets` bit 1) or instance (bit 2) a ray from `origin` along
    /// `direction` hits, as the last frame drew them: panels by their rectangles, instances by
    /// their world bounds. The first call switches the frame loop's publication of what rays
    /// can hit on; it answers from the next frame on.
    pub fn ray_cast(&self, origin: codebrix_hmd_graphics::glam::Vec3, direction: codebrix_hmd_graphics::glam::Vec3, targets: u32) -> Option<RayHitOut> {
        use codebrix_hmd_graphics::glam::{Vec2, Vec3};
        self.shared.ray_wanted.store(true, Ordering::Relaxed);
        let dir = direction.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let table = self.shared.rays.lock().unwrap_or_else(|e| e.into_inner());
        let mut best: Option<RayHitOut> = None;
        if targets & 1 != 0 {
            for (h, pose, size, pixels) in &table.panels {
                let normal = pose.orientation * Vec3::Z;
                let denom = dir.dot(normal);
                if denom.abs() < 1e-5 {
                    continue;
                }
                let t = (pose.position - origin).dot(normal) / denom;
                if t <= 0.0 || best.is_some_and(|b| b.distance <= t) {
                    continue;
                }
                let point = origin + dir * t;
                let local = pose.orientation.inverse() * (point - pose.position);
                let (u, v) = (local.x / size.x + 0.5, 0.5 - local.y / size.y);
                if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                    best = Some(RayHitOut { kind: 1, handle: *h, pixel: Vec2::new(u * pixels.0 as f32, v * pixels.1 as f32), point, distance: t });
                }
            }
        }
        if targets & 2 != 0 {
            for (h, min, max) in &table.instances {
                let (mut near, mut far) = (0.0f32, f32::INFINITY);
                let mut hit = true;
                for axis in 0..3 {
                    let (o, d, lo, hi) = (origin[axis], dir[axis], min[axis], max[axis]);
                    if d.abs() < 1e-12 {
                        if o < lo || o > hi {
                            hit = false;
                            break;
                        }
                        continue;
                    }
                    let (t1, t2) = ((lo - o) / d, (hi - o) / d);
                    near = near.max(t1.min(t2));
                    far = far.min(t1.max(t2));
                    if near > far {
                        hit = false;
                        break;
                    }
                }
                if hit && best.is_none_or(|b| near < b.distance) {
                    best = Some(RayHitOut { kind: 2, handle: *h, pixel: Vec2::ZERO, point: origin + dir * near, distance: near });
                }
            }
        }
        best
    }

    /// A texture made on the CALLING thread (its mip chain and upload; the frame loop only adds
    /// it), or None when the GPU is not up (then the frame loop makes it from the pixels).
    pub fn prepare_texture(&self, width: u32, height: u32, pixels: &[u8], options: &codebrix_hmd_graphics::TextureOptions) -> Option<Result<codebrix_hmd_graphics::PreparedTexture, String>> {
        let (device, queue) = self.shared.gpu()?;
        Some(codebrix_hmd_graphics::PreparedTexture::new(&device, &queue, width, height, pixels, options).map_err(|e| e.to_string()))
    }

    /// The world-space culling bounds of a model instance as last applied (`None`: not known
    /// yet, its model is loading).
    pub fn bounds(&self, h: Handle) -> SessionResult<Option<(codebrix_hmd_graphics::glam::Vec3, codebrix_hmd_graphics::glam::Vec3)>> {
        self.check(h, HandleKind::ModelInstance)?;
        Ok(self.shared.tables.lock().unwrap_or_else(|e| e.into_inner()).bounds.get(&h).copied())
    }

    /// A new panel at `placement` (hidden until it has content).
    pub fn panel_create(&self, placement: PanelPlacement) -> SessionResult<Handle> {
        self.require_open()?;
        let h = self.shared.handles.allocate(HandleKind::Panel);
        if let Err(e) = self.shared.queue.push(Command::PanelCreate { handle: h, placement }) {
            self.shared.handles.kill(h);
            self.shared.handles.release(h);
            return Err(queue_error(e));
        }
        Ok(h)
    }

    /// A new, empty 2D drawing (a command; the handle is valid at once).
    pub fn drawing_create(&self) -> SessionResult<Handle> {
        self.create(HandleKind::Drawing, |h| Command::Drawing(Box::new(crate::drawings::DrawingCommand::Create(h))))
    }

    /// Commits a drawing's whole description: the CBDS blob is read NOW, on the calling thread
    /// (resources from the uploaded ones, the fonts its text uses from `fonts`, drawing-font
    /// handles); the frame loop makes it into the drawing (a command). The drawing's clock is
    /// kept; a fixed clock takes the time the description carries.
    pub fn drawing_scene_set(&self, drawing: Handle, blob: &[u8], fonts: &[Handle]) -> SessionResult<()> {
        self.check(drawing, HandleKind::Drawing)?;
        let set = crate::drawing_services::font_set(fonts).map_err(|m| SessionError::new(ErrorKind::InvalidHandle, m))?;
        let (read, live) = crate::drawing_services::read_for_session(blob, &set).map_err(|m| SessionError::new(ErrorKind::InvalidArgument, m))?;
        let bytes = blob.len() as u64 * if live { 2 } else { 1 };
        let blob = live.then(|| Arc::<[u8]>::from(blob));
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::Scene { handle: drawing, drawing: Arc::new(read), fonts: set, bytes, blob })))
    }

    /// Sends a LIVE picture of the managed side's id to this session (made, or made again, with these
    /// pixels: straight RGBA8, rows top first): the drawings that name it show it, and writes change
    /// it in place without a new description (a command).
    pub fn drawing_live_set(&self, id: u64, width: u32, height: u32, rgba: Vec<u8>) -> SessionResult<()> {
        if width == 0 || height == 0 || width > 8192 || height > 8192 || rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
            return Err(SessionError::new(ErrorKind::InvalidArgument, format!("a live picture of {width} x {height} needs {} bytes of RGBA (1 to 8192 pixels a side)", u64::from(width) * u64::from(height) * 4)));
        }
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::LiveSet { id, width, height, pixels: Arc::new(rgba) })))
    }

    /// Writes pixels into a region (x, y, width, height) of a live picture sent to this session (a
    /// command): every drawing showing it is drawn again in the frame it is applied in.
    pub fn drawing_live_write(&self, id: u64, region: [u32; 4], rgba: Vec<u8>) -> SessionResult<()> {
        if region[2] == 0 || region[3] == 0 || rgba.len() as u64 != u64::from(region[2]) * u64::from(region[3]) * 4 {
            return Err(SessionError::new(ErrorKind::InvalidArgument, format!("a region of {} x {} needs {} bytes of RGBA", region[2], region[3], u64::from(region[2]) * u64::from(region[3]) * 4)));
        }
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::LiveWrite { id, region, pixels: Arc::new(rgba) })))
    }

    /// Lets go of a live picture sent to this session (a command).
    pub fn drawing_live_release(&self, id: u64) -> SessionResult<()> {
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::LiveRelease(id))))
    }

    /// Changes a drawing's clock (a command; see [`crate::drawings::clock_bits`]).
    pub fn drawing_clock_set(&self, drawing: Handle, change: crate::drawings::ClockChange) -> SessionResult<()> {
        self.check(drawing, HandleKind::Drawing)?;
        if change.mask & !crate::drawings::clock_bits::ALL != 0 {
            return Err(SessionError::new(ErrorKind::InvalidArgument, format!("clock change bits {:#x} are not known", change.mask)));
        }
        if change.mask & crate::drawings::clock_bits::FIXED != 0 && change.mask & crate::drawings::clock_bits::PLAYBACK != 0 {
            return Err(SessionError::new(ErrorKind::InvalidArgument, "a clock is either fixed or a playback, not both"));
        }
        if change.mask & crate::drawings::clock_bits::PLAYBACK != 0 {
            codebrix_hmd_animation::animation::PlaybackController::with_duration(change.duration, change.frames_per_second).map_err(|m| SessionError::new(ErrorKind::InvalidArgument, m))?;
        }
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::Clock { handle: drawing, change })))
    }

    /// A drawing's clock as the last frame left it (`None`: no frame has run since it was made).
    pub fn drawing_clock(&self, drawing: Handle) -> SessionResult<Option<crate::drawings::ClockOut>> {
        self.check(drawing, HandleKind::Drawing)?;
        Ok(self.shared.drawing_clocks.lock().unwrap_or_else(|e| e.into_inner()).get(&drawing).copied())
    }

    /// What a panel's stereo shift (one drawing drawn per eye) was last drawn with: the separation
    /// asked for and applied, the limits that applied, the largest disparities (`None`: the panel
    /// shows no stereo shift, or it has not been drawn yet).
    pub fn panel_stereo_state(&self, panel: Handle) -> SessionResult<Option<crate::drawings::StereoState>> {
        self.check(panel, HandleKind::Panel)?;
        Ok(self.shared.stereo_states.lock().unwrap_or_else(|e| e.into_inner()).get(&panel).copied())
    }

    /// A panel shows a drawing (or two with a wipe) at a pixel size, or (`None`) no drawing any more
    /// (a command).
    pub fn panel_drawing_attach(&self, panel: Handle, spec: Option<crate::drawings::AttachSpec>) -> SessionResult<()> {
        self.check(panel, HandleKind::Panel)?;
        if let Some(s) = &spec {
            self.check(s.drawing, HandleKind::Drawing)?;
            if let Some((second, _)) = &s.wipe {
                self.check(*second, HandleKind::Drawing)?;
                if *second == s.drawing {
                    return Err(SessionError::new(ErrorKind::InvalidArgument, "a wipe needs two different drawings"));
                }
            }
            match &s.stereo {
                None => {}
                Some(crate::drawings::StereoSpec::Pair { right, right_second, .. }) => {
                    self.check(*right, HandleKind::Drawing)?;
                    if *right == s.drawing {
                        return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo pair needs a different drawing for each eye (for one drawing with depth from its layers' parallax, ask for a stereo shift; for no depth, attach it alone)"));
                    }
                    match (&s.wipe, right_second) {
                        (Some((second, _)), Some(r)) => {
                            self.check(*r, HandleKind::Drawing)?;
                            if r == second || r == right {
                                return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo pair's wipe needs four different drawings (each eye's first and second)"));
                            }
                        }
                        (None, None) => {}
                        (Some(_), None) => return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo pair with a wipe needs the right eye's second drawing too")),
                        (None, Some(_)) => return Err(SessionError::new(ErrorKind::InvalidArgument, "the right eye's second drawing is for a wipe, and the attachment has none")),
                    }
                }
                Some(crate::drawings::StereoSpec::Shift { separation, viewing_distance, max_disparity_degrees }) => {
                    if max_disparity_degrees.is_some_and(|d| !(d.is_finite() && d > 0.0 && d <= 45.0)) {
                        return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo shift's largest disparity is above 0 and at most 45 degrees (or no limit)"));
                    }
                    if separation.is_some_and(|v| !v.is_finite()) {
                        return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo shift's eye separation must be a finite number of drawing units (0: no depth)"));
                    }
                    if !(viewing_distance.is_finite() && *viewing_distance >= 0.0) {
                        return Err(SessionError::new(ErrorKind::InvalidArgument, "a stereo shift's viewing distance must be 0 (the panel's own) or a positive number of metres"));
                    }
                }
            }
            let max = crate::drawings::MAX_DRAWING_SIDE;
            if s.width == 0 || s.height == 0 || s.width > max || s.height > max {
                return Err(SessionError::new(ErrorKind::InvalidArgument, format!("a drawing's texture on a panel is 1 to {max} pixels a side (it was {} x {})", s.width, s.height)));
            }
        }
        self.command(Command::Drawing(Box::new(crate::drawings::DrawingCommand::Attach { panel, spec: spec.map(Box::new) })))
    }

    /// The session's GPU as a context for the synchronous 2D renders (None before the GPU is up,
    /// or without one).
    pub fn gpu_context(&self) -> Option<codebrix_hmd_gpu::GpuContext> {
        let (device, queue) = self.shared.gpu()?;
        Some(codebrix_hmd_gpu::GpuContext::from_device(device, queue, ""))
    }

    /// Opens (or nests) the calling thread's batch.
    pub fn batch_begin(&self) -> SessionResult<()> {
        self.require_open()?;
        self.shared.queue.begin();
        Ok(())
    }

    /// Closes one level of the calling thread's batch.
    pub fn batch_commit(&self) -> SessionResult<()> {
        match self.shared.queue.commit() {
            Ok(true) => Ok(()),
            Ok(false) => Err(SessionError::new(ErrorKind::WrongState, "no batch is open on this thread")),
            Err(e) => Err(queue_error(e)),
        }
    }

    /// The newest frame.
    pub fn latest_frame(&self) -> Option<FrameSnapshot> {
        self.shared.frames.latest()
    }

    /// Waits for a frame newer than `after` (`None`: timed out).
    pub fn wait_frame(&self, after: u64, timeout: Duration) -> SessionResult<Option<FrameSnapshot>> {
        if self.shared.headless {
            // Nothing makes frames while the caller waits: the newest is all there is.
            return Ok(self.shared.frames.latest().filter(|f| f.frame > after));
        }
        self.require_open()?;
        let shared = &self.shared;
        Ok(shared.frames.wait(after, timeout, &|| shared.quit_requested() || shared.state().0 == SessionState::Failed))
    }

    /// Takes up to `max` events.
    pub fn poll_events(&self, max: usize) -> Vec<Event> {
        self.shared.events.poll(max)
    }

    /// The statistics.
    pub fn statistics(&self) -> Statistics {
        *self.shared.stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The last rendered eye image(s) as RGBA8 (`which`: 0 left, 1 right, 2 side by side).
    /// Headless sessions with a GPU only: a live session answers `Unsupported`.
    pub fn capture_eyes(&self, which: u32) -> SessionResult<(u32, u32, Vec<u8>)> {
        self.require_open()?;
        if which > 2 {
            return Err(SessionError::new(ErrorKind::InvalidArgument, format!("which {which} must be 0 (left), 1 (right) or 2 (side by side)")));
        }
        let Kind::Headless(engine) = &self.kind else {
            return Err(SessionError::new(ErrorKind::Unsupported, "the eye images are captured from headless sessions only, not from a live session"));
        };
        let engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        let h = engine.as_ref().ok_or_else(|| SessionError::new(ErrorKind::WrongState, "the session is closed"))?;
        match h.runner.read_eyes(which).map_err(|e| SessionError::new(ErrorKind::Gpu, e))? {
            Some(image) => Ok(image),
            None => Err(SessionError::new(ErrorKind::WrongState, "no frame has been rendered yet (a headless session without a GPU renders nothing)")),
        }
    }

    /// Headless only: runs one simulated frame with `scripted` and returns its snapshot.
    pub fn step(&self, scripted: &ScriptedFrame) -> SessionResult<FrameSnapshot> {
        let Kind::Headless(engine) = &self.kind else {
            return Err(SessionError::new(ErrorKind::WrongState, "only a headless session is stepped"));
        };
        self.require_open()?;
        let mut engine = engine.lock().unwrap_or_else(|e| e.into_inner());
        let h = engine.as_mut().ok_or_else(|| SessionError::new(ErrorKind::WrongState, "the session is closed"))?;
        let Headless { runner, app, control } = h;
        runner.step(app, scripted, control, &mut |_, _, _| (Vec::new(), None)).map_err(|e| SessionError::new(ErrorKind::Internal, e))?;
        if control.quit {
            control.quit = false;
        }
        self.shared.frames.latest().ok_or_else(|| SessionError::new(ErrorKind::Internal, "no frame was published"))
    }
}

/// The runtime's control at the start of a session: the eye height and what the application uses
/// the controllers for.
fn control_for(eye_height: f32, controller_use: codebrix_hmd_runtime::ControllerUse) -> Control {
    let mut control = Control::new(eye_height);
    control.controller_use = controller_use;
    control
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
