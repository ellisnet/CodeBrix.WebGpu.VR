//! 2D DRAWINGS ON PANELS: the session's side of `codebrix-hmd-animation`.
//!
//! A drawing is a session object with a handle ([`HandleKind::Drawing`](crate::handles::HandleKind::Drawing)). The application commits
//! its whole DESCRIPTION (a CBDS blob, read into a [`CbdsDrawing`] on the CALLING thread with the
//! uploaded resources and the drawing fonts named with it, [`crate::drawing_services`]), sets its
//! CLOCK, and ATTACHES it to a panel at a chosen pixel size, optionally wiped with a second drawing.
//! The render thread keeps, per drawing:
//!
//! * the description last committed and the fonts it was read with;
//! * the CLOCK: a fixed time (the managed `DrawingSession.Time`; each commit carries it) or a
//!   [`PlaybackController`] (the managed `DrawingSession.Playback`) whose play, pause, seek, speed,
//!   loop and largest step are commands and which advances by the scene time's step every frame;
//!   a replacement of the description keeps the clock;
//! * a retained [`Drawing`] made from the description on the render thread (replaced whole on each
//!   commit; on a failure the previous one stays and a `ResourceFailed` event says why).
//!
//! Each frame ([`DrawingHost::advance`], in the update): every clock advances, every drawing is
//! brought to its clock's time, and the cues of its timeline entered and left - and the end of a
//! playback that does not loop - become `DrawingCue` events; the clocks are published for
//! [`crate::session::Session::drawing_clock`]. Then ([`DrawingHost::render`], before the eye
//! passes): every attachment whose panel is SHOWN is drawn into the panel's texture ONLY when its
//! drawing's description, its time, its look, its wipe or its size changed since it was last drawn
//! there; the renders of a frame go in one command buffer submitted before the eyes'. The panel
//! shows the texture (sRGB-encoded, PREMULTIPLIED alpha, as the renderer writes it) in both eyes,
//! in one pass or two. A still or paused drawing costs nothing per frame.
//!
//! THREADS: the drawings, the session's live pictures and the 2D renderer are not `Send` (the text
//! engine shares parsed fonts through reference counts), so they live in a BOUND part that only one
//! thread ever touches. A LIVE session's frame loop never changes thread: the part lives on it (a
//! `ThreadBound` checked on every use). A HEADLESS session is stepped by its callers, from any
//! thread: its part lives on a drawing thread of its own ("codebrix-hmd-2d"), to which every use
//! is handed as a job that the caller waits for - so a step from a new thread uses the same
//! drawings (nothing is made again, no cue is reported twice) and nothing is ever leaked. Closing
//! the session stops that thread, which drops the part there. [`debug_counts`] counts the bound
//! parts and the drawings alive, and the parts ever let go without being dropped (a live frame
//! loop that moved thread: never expected, counted to prove it).
//!
//! STEREO PANELS (`AttachSpec::stereo`): a panel may show a DIFFERENT picture to each eye, so
//! that its drawing seems to lie in front of or behind the panel's surface. Its texture then has
//! two layers (0 the left eye's picture, 1 the right eye's; the panel renderer shows each eye its
//! layer, in two passes or in one multiview pass), and it is drawn in one of two ways:
//!
//! * [`StereoSpec::Pair`] - TWO DRAWINGS, one per eye (the application makes them differ): each
//!   eye's layer is drawn only when ITS drawing (or its wipe) changed. With `clocks_together` the
//!   right eye's drawings take the left eye's clocks every frame (natively, after the clocks
//!   advance), so the eyes never show different times whatever drives the left one.
//! * [`StereoSpec::Shift`] - ONE DRAWING DRAWN TWICE with the view stepped sideways per eye
//!   ([`SessionRenderOptions::eye_shift`]): each layer's PARALLAX becomes its depth. THE
//!   CONVENTION: the right eye's picture of a layer of parallax `p` lies `p * separation` drawing
//!   units to the right of the left eye's; positive (`p * separation > 0`) is seen BEHIND the
//!   surface, negative in front of it, parallax 0 (a heads-up layer) on it. Both eyes are drawn
//!   in the frames where the drawing changed, never otherwise; a separation of 0 is a mono
//!   attachment (one texture layer, one redraw). THE DEFAULT SEPARATION is
//!   [`DEFAULT_SEPARATION_FRACTION`] (2 %) of the drawing's calibrated width: a layer of parallax 1
//!   sits 2 % of the panel's width "behind" - about 0.6 degrees of disparity on a 1 m panel at
//!   2 m. THE LIMITS ([`effective_separation`]): (1) a SETTING, on by default: no layer's
//!   disparity beyond [`DEFAULT_MAX_DISPARITY_DEGREES`] (2 degrees) of visual angle at the viewing
//!   distance (the application may choose another maximum, or switch it off); (2) ALWAYS: nothing
//!   behind the surface beyond the wearer's EYE SEPARATION on the panel (at that much a layer is
//!   infinitely far; more would make the eyes turn outwards, which they cannot). The separation is
//!   scaled down (every layer's depth in proportion, their order kept) until the layer with the
//!   largest parallax fits. WHY THESE NUMBERS (OBSERVED, then CHOSEN): with the stereo sample on
//!   the headset, the wearer judged hand-shifted pictures clearly three-dimensional, comfortable
//!   and controllable from less depth to more up to three times a 1 % separation - about 1.7
//!   degrees behind (at, and just past, that wearer's eye separation on the panel) and 0.45
//!   degrees in front at 2 m; a 1-degree comfort limit (the stereo-film rule of thumb) would hold
//!   this form to half of that. 2 degrees admits that whole range; the eye separation is the
//!   physical bound behind. The viewing distance is the application's (`viewing_distance`) or, at 0, the
//!   panel's distance from the eyes in the frame it is drawn in. What was applied is published
//!   per panel ([`StereoState`], `cbhmd_panel_stereo_state`).
//!
//! A consumer of a panel with only one view: a capture of one eye shows that eye's picture.
//!
//! BATCHES: a description (a `Scene` command) is made into a drawing when its batch is applied, in
//! the frame's update. A batch is applied whole (`commands`): the commands after a description in
//! the same batch - its clock, the attachment - take effect in the same frame however long making
//! it took. A description so large that making it overruns the frame's command budget delays that
//! frame (a live session may miss a refresh); the batches committed after it wait for the next frame.

use std::collections::{HashMap, HashSet};
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::thread::ThreadId;
use std::time::Instant;

use codebrix_hmd_animation::animation::PlaybackController;
use codebrix_hmd_animation::rendering::{OffscreenRenderer, VectorScene};
use codebrix_hmd_animation::vr::cbds::CbdsDrawing;
use codebrix_hmd_animation::vr::{Drawing, DrawingEvent, FontSet};
use codebrix_hmd_animation::{SessionRenderOptions, SessionWipe};
use codebrix_hmd_gpu::{GpuContext, wgpu};

use crate::events::{Event, EventKind};
use crate::handles::Handle;
use crate::session::Shared;

/// The texture format of the panels' drawings (the renderer encodes on write; the panel samples
/// premultiplied linear colour back).
pub const DRAWING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The largest side of a drawing's texture on a panel, pixels.
pub const MAX_DRAWING_SIDE: u32 = 4096;
/// The default longer side of a drawing's texture on a panel, pixels (what the managed side uses
/// when the application gives no size): OBSERVED on the development machine's integrated GPU, a
/// text panel costs about 1.1 ms per redraw at 1024 x 1024, a Lottie animation about 3.2 ms.
pub const DEFAULT_DRAWING_SIDE: u32 = 1024;

/// `DrawingCue` events' `i0`: the drawing's time entered a cue of its timeline (text: the cue).
pub const CUE_ENTERED: i32 = 0;
/// `DrawingCue` events' `i0`: the drawing's time left a cue.
pub const CUE_LEFT: i32 = 1;
/// `DrawingCue` events' `i0`: a playback that does not loop reached its end.
pub const PLAYBACK_ENDED: i32 = 2;

/// Clock change bits ([`ClockChange::mask`]), applied in this order.
pub mod clock_bits {
    /// The clock becomes FIXED at `time` (a playback controller is let go).
    pub const FIXED: u32 = 1;
    /// The clock becomes a PLAYBACK over a timeline of `duration` and `frames_per_second` (kept
    /// when it already is one over the same timeline).
    pub const PLAYBACK: u32 = 2;
    /// The playback's speed.
    pub const SPEED: u32 = 4;
    /// Whether the playback loops.
    pub const LOOPING: u32 = 8;
    /// The playback's largest step.
    pub const MAX_STEP: u32 = 16;
    /// Seek the playback to `time`.
    pub const SEEK: u32 = 32;
    /// Play (`playing`) or pause the playback (play at the end of a playback that does not loop
    /// starts it again, as `PlaybackController.Play` does).
    pub const PLAYING: u32 = 64;
    /// Every bit.
    pub const ALL: u32 = 127;
}

/// A change of a drawing's clock (`cbhmd_drawing_clock_set`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClockChange {
    /// What changes ([`clock_bits`]).
    pub mask: u32,
    /// The fixed time, or the seek target, seconds.
    pub time: f64,
    /// Play (true) or pause.
    pub playing: bool,
    /// The playback's speed.
    pub speed: f64,
    /// Loop.
    pub looping: bool,
    /// The largest step, seconds.
    pub max_step: f64,
    /// The playback timeline's duration, seconds.
    pub duration: f64,
    /// The playback timeline's frame rate.
    pub frames_per_second: f64,
}

/// A drawing's clock as the last frame left it (`cbhmd_drawing_clock_read`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ClockOut {
    /// The drawing's time, seconds.
    pub time: f64,
    /// A playback controller drives the clock.
    pub playback: bool,
    /// It is playing.
    pub playing: bool,
    /// It is at the end of its timeline.
    pub at_end: bool,
    /// The frame this was published in.
    pub frame: u64,
    /// How many times the drawing was drawn into a panel so far.
    pub redraws: u64,
}

/// How a drawing looks on one panel (the managed `SessionRenderOptions` of `Panel.Attach`).
pub type DrawingLook = SessionRenderOptions;

/// The look a panel gives a drawing when the application gives none: the whole drawing, its
/// background included, as authored - the texture cleared to the drawing's surface clear colour
/// first, as C#'s live render clears its canvas (the panel's texture is the canvas: its margins
/// outside the drawing rectangle show that colour, composited premultiplied over the world;
/// transparent, the default, shows the world there).
pub fn default_look() -> DrawingLook {
    SessionRenderOptions { include_background: true, clear_surface: true, ..SessionRenderOptions::default() }
}

/// The default eye separation of a [`StereoSpec::Shift`] attachment, as a fraction of the
/// drawing's calibrated width (see the module's text).
pub const DEFAULT_SEPARATION_FRACTION: f32 = 0.02;
/// The default largest disparity of any layer of a [`StereoSpec::Shift`] attachment, degrees of
/// visual angle at the viewing distance (a setting; see the module's text).
pub const DEFAULT_MAX_DISPARITY_DEGREES: f32 = 2.0;
/// The viewing distance used when the panel's is not known (not shown in the frame it is drawn
/// in), metres.
pub const FALLBACK_VIEWING_DISTANCE: f32 = 2.0;
/// The eye separation used when the wearer's is not known, metres.
pub const FALLBACK_EYE_SEPARATION: f32 = 0.063;

/// How a STEREO panel's two pictures are drawn (see the module's text).
#[derive(Debug, Clone, PartialEq)]
pub enum StereoSpec {
    /// Two drawings: the attachment's `drawing` (and its wipe's second) for the left eye, these for
    /// the right eye.
    Pair {
        /// The right eye's drawing.
        right: Handle,
        /// The right eye's second drawing of a wipe (Some exactly when the attachment has a wipe).
        right_second: Option<Handle>,
        /// The right eye's drawings take the left eye's clocks every frame.
        clocks_together: bool,
    },
    /// One drawing (and its wipe's second) drawn once per eye with the view stepped sideways.
    Shift {
        /// The eye separation, the drawing's calibrated units (None: the default,
        /// [`DEFAULT_SEPARATION_FRACTION`] of its calibrated width); its sign is the direction
        /// of depth (see the module's text). Never 0 here (0 is a mono attachment).
        separation: Option<f32>,
        /// The viewing distance the limits are worked out at, metres (0: the panel's distance
        /// from the eyes in the frame it is drawn in).
        viewing_distance: f32,
        /// The largest disparity of any layer, degrees at the viewing distance (None: no such
        /// limit - only the eye-separation bound behind the surface applies).
        max_disparity_degrees: Option<f32>,
    },
}

/// What the limits of a [`StereoSpec::Shift`] need to know of a panel this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelGeometry {
    /// The panel's width, metres.
    pub width: f32,
    /// Its distance from the middle of the eyes, metres.
    pub distance: f32,
    /// The wearer's eye separation, metres.
    pub eye_separation: f32,
}

/// Which limit scaled a [`StereoSpec::Shift`]'s separation down (bits of [`StereoState::limited`]).
pub mod limited_by {
    /// The largest disparity setting (degrees at the viewing distance).
    pub const ANGLE: u32 = 1;
    /// The eye separation, behind the surface.
    pub const EYE_SEPARATION: u32 = 2;
    /// The panel's size was not known when it was drawn (not shown then): held to the default.
    pub const UNKNOWN_PANEL: u32 = 4;
}

/// What a [`StereoSpec::Shift`] attachment was last drawn with (`cbhmd_panel_stereo_state`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StereoState {
    /// The separation asked for, drawing units (the default worked out when none was given).
    pub requested: f32,
    /// The separation drawn with, drawing units.
    pub applied: f32,
    /// Which limits scaled it down ([`limited_by`]; 0: none).
    pub limited: u32,
    /// The largest disparity behind the surface of any layer as drawn, degrees at the viewing distance.
    pub behind_degrees: f32,
    /// The largest disparity in front of the surface, degrees.
    pub front_degrees: f32,
    /// The viewing distance used, metres.
    pub distance: f32,
    /// The eye separation used, metres.
    pub eye_separation: f32,
    /// A drawing unit's size on the panel, metres.
    pub metres_per_unit: f32,
    /// The largest-disparity setting in force (degrees; 0: none).
    pub max_disparity_degrees: f32,
    /// The frame it was drawn in.
    pub frame: u64,
}

/// The separation a [`StereoSpec::Shift`] attachment is drawn with: `requested` (drawing units)
/// scaled down, if needed, so that no layer passes the limits (see the module's text): at most
/// `max_degrees` of disparity at the viewing distance (None: no such limit), and never beyond the
/// eye separation behind the surface. `parallax` is (the largest positive parallax, the most
/// negative) of the drawn layers; `metres_per_unit` is a drawing unit's size on the panel;
/// `distance` the viewing distance and `eye_separation` the wearer's, metres (fallbacks when not
/// known). Returns what was drawn ([`StereoState`] without its frame).
pub fn effective_separation(requested: f32, parallax: (f32, f32), metres_per_unit: f32, distance: f32, eye_separation: f32, max_degrees: Option<f32>) -> StereoState {
    let distance = if distance.is_finite() && distance > 0.05 { distance } else { FALLBACK_VIEWING_DISTANCE };
    let eye_separation = if eye_separation.is_finite() && eye_separation > 0.03 { eye_separation } else { FALLBACK_EYE_SEPARATION };
    let max_degrees = max_degrees.filter(|d| d.is_finite() && *d > 0.0);
    let mut state = StereoState { requested, distance, eye_separation, metres_per_unit, max_disparity_degrees: max_degrees.unwrap_or(0.0), ..StereoState::default() };
    if !(requested.is_finite() && metres_per_unit.is_finite() && metres_per_unit > 0.0) {
        return state;
    }
    // The largest disparity behind the surface (p * s > 0) and in front of it, metres on the panel.
    let (high, low) = parallax;
    let extremes = |s: f32| {
        let d = [high * s * metres_per_unit, low * s * metres_per_unit];
        (d.iter().copied().fold(0.0f32, f32::max), d.iter().map(|x| -x).fold(0.0f32, f32::max))
    };
    let (behind, front) = extremes(requested);
    let mut factor = 1.0f32;
    if let Some(deg) = max_degrees {
        let angle = distance * deg.to_radians().tan();
        if behind.max(front) > angle {
            factor = angle / behind.max(front);
            state.limited |= limited_by::ANGLE;
        }
    }
    if behind * factor > eye_separation {
        factor = eye_separation / behind;
        state.limited = limited_by::EYE_SEPARATION;
    }
    state.applied = requested * factor;
    let (behind, front) = extremes(state.applied);
    state.behind_degrees = (behind / distance).atan().to_degrees();
    state.front_degrees = (front / distance).atan().to_degrees();
    state
}

/// What a panel shows of drawings.
#[derive(Debug, Clone, PartialEq)]
pub struct AttachSpec {
    /// The drawing (shown alone, or the wipe's first).
    pub drawing: Handle,
    /// The wipe's second drawing and the wipe (progress, edge, softness).
    pub wipe: Option<(Handle, SessionWipe)>,
    /// The texture's size, pixels.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// The look of the first drawing.
    pub look: DrawingLook,
    /// The look of the second.
    pub second_look: DrawingLook,
    /// The refraction description of the looks (a CBDS blob, one layer per refraction) when it names
    /// LIVE pictures: it is read again on the drawing thread at each redraw, with the session's live
    /// pictures, so water made from a live picture follows the application's writes (the looks'
    /// refractions as read at the attach stand in until then). None otherwise.
    pub refraction_blob: Option<Arc<[u8]>>,
    /// The layer (1-based; 0 none) of the refraction description each look's refraction is.
    pub refraction_layers: [u8; 2],
    /// A STEREO panel (see the module's text); None: both eyes see one picture.
    pub stereo: Option<StereoSpec>,
}

impl AttachSpec {
    /// The drawings it shows (the right eye's too).
    pub fn drawings(&self) -> Vec<Handle> {
        let mut all = vec![self.drawing];
        all.extend(self.wipe.as_ref().map(|w| w.0));
        if let Some(StereoSpec::Pair { right, right_second, .. }) = &self.stereo {
            all.push(*right);
            all.extend(*right_second);
        }
        all
    }

    /// Whether its texture has a picture per eye.
    pub fn is_stereo(&self) -> bool {
        self.stereo.is_some()
    }
}

/// A panel's new texture of drawings (from [`DrawingHost::apply`]): the panel shows it from the
/// next frame - its one picture, or (stereo) layer 0 to the left eye and layer 1 to the right.
#[derive(Debug, Clone)]
pub struct ShownDrawing {
    /// The panel.
    pub panel: Handle,
    /// The texture (two layers when stereo).
    pub texture: wgpu::Texture,
    /// Its view (a mono texture's whole; layer 0 of a stereo one).
    pub view: wgpu::TextureView,
    /// Its size, pixels.
    pub size: (u32, u32),
    /// A picture per eye.
    pub stereo: bool,
}

/// A drawing command (applied by the frame loop).
#[derive(Debug, Clone)]
pub enum DrawingCommand {
    /// A new, empty drawing.
    Create(Handle),
    /// A committed description and the fonts it was read with.
    Scene {
        /// The drawing.
        handle: Handle,
        /// The description.
        drawing: Arc<CbdsDrawing>,
        /// Its fonts.
        fonts: FontSet,
        /// The blob's size (what it counts against the command queue).
        bytes: u64,
        /// The blob itself when it names LIVE pictures: it is read again on the frame loop's thread,
        /// where the session's live pictures are (the reading thread checked it with stand-ins).
        blob: Option<Arc<[u8]>>,
    },
    /// A clock change.
    Clock {
        /// The drawing.
        handle: Handle,
        /// What changes.
        change: ClockChange,
    },
    /// A live picture of the managed side's id (`LivePicture`): made, or remade, with these pixels
    /// (straight RGBA8, rows top first).
    LiveSet {
        /// The managed side's id.
        id: u64,
        /// Width, pixels.
        width: u32,
        /// Height, pixels.
        height: u32,
        /// The pixels.
        pixels: Arc<Vec<u8>>,
    },
    /// Pixels written into a region of a live picture (the drawings showing it are drawn again).
    LiveWrite {
        /// The managed side's id.
        id: u64,
        /// The region: x, y, width, height.
        region: [u32; 4],
        /// The region's pixels (tight rows).
        pixels: Arc<Vec<u8>>,
    },
    /// A live picture is no longer needed.
    LiveRelease(u64),
    /// A panel shows a drawing (or two with a wipe), or (None) no drawing any more.
    Attach {
        /// The panel.
        panel: Handle,
        /// What it shows.
        spec: Option<Box<AttachSpec>>,
    },
}

impl PartialEq for DrawingCommand {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (DrawingCommand::Create(a), DrawingCommand::Create(b)) => a == b,
            (DrawingCommand::Scene { handle: a, drawing: da, fonts: fa, .. }, DrawingCommand::Scene { handle: b, drawing: db, fonts: fb, .. }) => a == b && Arc::ptr_eq(da, db) && fa == fb,
            (DrawingCommand::Clock { handle: a, change: ca }, DrawingCommand::Clock { handle: b, change: cb }) => a == b && ca == cb,
            (DrawingCommand::Attach { panel: a, spec: sa }, DrawingCommand::Attach { panel: b, spec: sb }) => a == b && sa == sb,
            (DrawingCommand::LiveSet { id: a, pixels: pa, .. }, DrawingCommand::LiveSet { id: b, pixels: pb, .. }) => a == b && Arc::ptr_eq(pa, pb),
            (DrawingCommand::LiveWrite { id: a, pixels: pa, .. }, DrawingCommand::LiveWrite { id: b, pixels: pb, .. }) => a == b && Arc::ptr_eq(pa, pb),
            (DrawingCommand::LiveRelease(a), DrawingCommand::LiveRelease(b)) => a == b,
            _ => false,
        }
    }
}

impl DrawingCommand {
    /// The bytes this command counts against the queue's capacity.
    pub fn bytes(&self) -> u64 {
        match self {
            DrawingCommand::Scene { bytes, .. } => *bytes,
            DrawingCommand::LiveSet { pixels, .. } | DrawingCommand::LiveWrite { pixels, .. } => pixels.len() as u64,
            _ => 0,
        }
    }
}

/// A value usable only on the thread that made it (see the module's text): `Send` so that the
/// session's application can be, sound because every access checks the thread and a value seen
/// from another thread is never touched again - not even dropped.
struct ThreadBound<T> {
    owner: ThreadId,
    value: ManuallyDrop<T>,
}

// SAFETY: the value is only ever reached through `get_mut` on its owner thread, and dropped only
// there (`Drop` leaks it elsewhere), so moving the wrapper between threads never moves an access.
unsafe impl<T> Send for ThreadBound<T> {}

impl<T> ThreadBound<T> {
    fn new(value: T) -> Self {
        ThreadBound { owner: std::thread::current().id(), value: ManuallyDrop::new(value) }
    }

    fn get_mut(&mut self) -> Option<&mut T> {
        (std::thread::current().id() == self.owner).then(|| &mut *self.value)
    }
}

impl<T> Drop for ThreadBound<T> {
    fn drop(&mut self) {
        if std::thread::current().id() == self.owner {
            // SAFETY: dropped once, on its own thread, never used again.
            unsafe { ManuallyDrop::drop(&mut self.value) };
        } else {
            BOUND_LEAKED.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The clock of a drawing.
#[derive(Debug, Clone)]
enum Clock {
    Fixed(f64),
    Playback(PlaybackController),
}

impl Clock {
    fn time(&self) -> f64 {
        match self {
            Clock::Fixed(t) => *t,
            Clock::Playback(p) => p.time(),
        }
    }
}

/// A drawing as the frame loop keeps it (plain data).
struct Entry {
    description: Option<(Arc<CbdsDrawing>, FontSet)>,
    /// The blob, kept when the description names live pictures (made again on a new thread from it).
    live_blob: Option<Arc<[u8]>>,
    /// Counts the commits (an attachment redraws when it changes).
    revision: u64,
    clock: Clock,
    ended: bool,
    redraws: u64,
}

/// What a picture of an attachment was last drawn from: (revision, time) of its drawing and of its
/// wipe's second, the live pictures' version, and (stereo shift) the separation asked for and the
/// viewing distance setting.
type DrawnKey = ([(u64, u64); 2], u64, (u32, u32));

/// A panel showing drawings.
struct Attachment {
    spec: AttachSpec,
    texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// A stereo texture's layer views (0 left, 1 right).
    layers: Option<[wgpu::TextureView; 2]>,
    /// What each picture was last drawn from (a mono attachment uses the first).
    drawn: [Option<DrawnKey>; 2],
    /// The last separation reported as scaled down by a limit (bits; reported once each).
    clamp_reported: Option<u32>,
    /// What a stereo shift was last drawn with.
    stereo_state: Option<StereoState>,
}

/// One eye of a stereo shift to draw: the eye's sign (-1 left, +1 right), the separation asked
/// for (NaN: the default), the viewing distance setting, the largest-disparity setting, the
/// panel's geometry.
#[derive(Clone, Copy)]
struct ShiftWork {
    sign: f32,
    asked: f32,
    distance_setting: f32,
    max_degrees: Option<f32>,
    geometry: Option<PanelGeometry>,
}

/// One picture to draw this frame.
struct Work {
    panel: Handle,
    /// Which picture: 0 the left eye's (or a mono attachment's one), 1 the right eye's.
    eye: usize,
    key: DrawnKey,
    view: wgpu::TextureView,
    /// The drawing and the wipe's second drawn into it.
    first: Handle,
    second: Option<(Handle, SessionWipe)>,
    spec: AttachSpec,
    /// A stereo shift: the eye's sign (-1 left, +1 right), the separation asked for, the
    /// viewing distance setting, the panel's geometry.
    shift: Option<ShiftWork>,
}

/// What lives on the thread that draws (see the module's text): the live pictures, the renderer and
/// its GPU timer, the retained drawings, a scene to record.
struct Bound {
    /// The session's live pictures on this thread (made from the copies of their pixels).
    lives: HashMap<u64, codebrix_hmd_animation::images::LivePicture>,
    renderer: Option<OffscreenRenderer>,
    timer: Option<DrawTimer>,
    drawings: HashMap<Handle, (u64, Drawing)>,
    scene: VectorScene,
}

/// Bound parts alive in the process (a debug counter for leak checks; [`debug_counts`]).
static BOUND_ALIVE: AtomicUsize = AtomicUsize::new(0);
/// Bound parts let go without being dropped (a live session's frame loop moved thread: never
/// expected; 0 is the proof that no drawing leaks).
static BOUND_LEAKED: AtomicUsize = AtomicUsize::new(0);

impl Bound {
    fn new() -> Bound {
        BOUND_ALIVE.fetch_add(1, Ordering::Relaxed);
        Bound { lives: HashMap::new(), renderer: None, timer: None, drawings: HashMap::new(), scene: VectorScene::new() }
    }

    /// The renderer and its timer, made at the first use with a GPU.
    fn ensure_renderer(&mut self, gpu: &GpuContext) {
        if self.renderer.is_none() {
            self.renderer = Some(OffscreenRenderer::new(gpu, DRAWING_FORMAT));
            self.timer = DrawTimer::new(gpu.device(), gpu.queue());
        }
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        BOUND_ALIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The process's 2D object counts (for leak checks): retained drawings alive (every session's and
/// the services'), bound parts alive, bound parts leaked.
pub fn debug_counts() -> (usize, usize, usize) {
    (Drawing::alive(), BOUND_ALIVE.load(Ordering::Relaxed), BOUND_LEAKED.load(Ordering::Relaxed))
}

/// A job for the drawing thread.
type Job = Box<dyn FnOnce(&mut Bound) + Send + 'static>;

/// The thread a HEADLESS session's 2D part lives on (see the module's text): jobs run there one at
/// a time, each WAITED for by the caller; the bound part is made there and dropped there when the
/// worker stops (the session closes).
struct Worker {
    jobs: Option<std::sync::mpsc::Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start() -> Worker {
        let (jobs, inbox) = std::sync::mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name("codebrix-hmd-2d".to_string())
            .spawn(move || {
                let mut bound = Bound::new();
                while let Ok(job) = inbox.recv() {
                    job(&mut bound);
                }
                // `bound` (the drawings, the renderer, the live pictures) is dropped here, on its own thread.
            })
            .expect("the 2D drawing thread can be started");
        Worker { jobs: Some(jobs), thread: Some(thread) }
    }

    /// Runs `f` on the drawing thread and returns its result (a panic in it is raised again here).
    fn run<'a, R: Send + 'a>(&self, f: impl FnOnce(&mut Bound) -> R + Send + 'a) -> R {
        let (reply, answer) = std::sync::mpsc::sync_channel::<std::thread::Result<R>>(1);
        let job: Box<dyn FnOnce(&mut Bound) + Send + 'a> = Box::new(move |bound: &mut Bound| {
            let _ = reply.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(bound))));
        });
        // SAFETY: the job may borrow from this call's caller ('a); this call does not return before the
        // job has run (its answer arrives) or has been dropped unrun (the answer channel closes when the
        // job, which owns its sender, is dropped) - so nothing the job borrows is used after 'a ends.
        let job: Job = unsafe { std::mem::transmute::<Box<dyn FnOnce(&mut Bound) + Send + 'a>, Job>(job) };
        if let Some(jobs) = &self.jobs {
            // A failed send hands the job back inside the error, dropped here (the borrow is still live).
            let _ = jobs.send(job);
        }
        match answer.recv() {
            Ok(Ok(r)) => r,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => panic!("the 2D drawing thread has stopped"),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the inbox ends the thread's loop; joining waits for the bound part to be dropped there.
        self.jobs.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Where the bound part lives: on the caller's thread (a LIVE session: its frame loop never
/// changes thread), or on a worker thread of its own (a HEADLESS session, whose steps may come from
/// any thread).
enum Executor {
    Inline(Option<ThreadBound<Bound>>),
    Worker(Worker),
}

impl Executor {
    fn run<'a, R: Send + 'a>(&mut self, f: impl FnOnce(&mut Bound) -> R + Send + 'a) -> R {
        match self {
            Executor::Worker(w) => w.run(f),
            Executor::Inline(slot) => {
                if slot.as_mut().is_none_or(|b| b.get_mut().is_none()) {
                    if let Some(old) = slot.take() {
                        // Made on another thread (a live frame loop that moved: not expected): let go of
                        // it there, counted (see the module's text).
                        BOUND_LEAKED.fetch_add(1, Ordering::Relaxed);
                        std::mem::forget(old);
                    }
                    *slot = Some(ThreadBound::new(Bound::new()));
                }
                f(slot.as_mut().and_then(|b| b.get_mut()).expect("made on this thread above"))
            }
        }
    }
}

/// Times the GPU work of a frame's 2D redraws: a timestamp before the first and after the last,
/// read back a few frames later without waiting.
struct DrawTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: Vec<(wgpu::Buffer, Arc<AtomicU8>)>,
    target: wgpu::TextureView,
    period_ns: f64,
    latest_ms: Option<f32>,
}

const FREE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const READY: u8 = 3;

impl DrawTimer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<DrawTimer> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("codebrix-hmd-session 2D timing"), ty: wgpu::QueryType::Timestamp, count: 2 });
        let resolve = device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-session 2D timing resolve"), size: 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let readback = (0..4).map(|_| (device.create_buffer(&wgpu::BufferDescriptor { label: Some("codebrix-hmd-session 2D timing read-back"), size: 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }), Arc::new(AtomicU8::new(FREE)))).collect();
        let target = device
            .create_texture(&wgpu::TextureDescriptor { label: Some("codebrix-hmd-session 2D timing mark"), size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R8Unorm, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[] })
            .create_view(&Default::default());
        Some(DrawTimer { queries, resolve, readback, target, period_ns: f64::from(queue.get_timestamp_period()), latest_ms: None })
    }

    /// An empty pass writing timestamp `index`.
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, index: u32) {
        let writes = wgpu::RenderPassTimestampWrites { query_set: &self.queries, beginning_of_pass_write_index: Some(index), end_of_pass_write_index: None };
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("codebrix-hmd-session 2D timing mark"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.target, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Discard } })],
            depth_stencil_attachment: None,
            timestamp_writes: Some(writes),
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }

    /// Copies the two timestamps into a free read-back buffer (its index; None: none free).
    fn finish(&self, encoder: &mut wgpu::CommandEncoder) -> Option<usize> {
        let i = self.readback.iter().position(|(_, s)| s.load(Ordering::Acquire) == FREE)?;
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback[i].0, 0, 16);
        self.readback[i].1.store(COPIED, Ordering::Release);
        Some(i)
    }

    /// After the submit: maps the buffer just copied into; reads every buffer that came back.
    fn submitted(&mut self, device: &wgpu::Device, copied: Option<usize>) {
        if let Some(i) = copied {
            let state = self.readback[i].1.clone();
            state.store(MAPPING, Ordering::Release);
            self.readback[i].0.slice(..).map_async(wgpu::MapMode::Read, move |r| state.store(if r.is_ok() { READY } else { FREE }, Ordering::Release));
        }
        let _ = device.poll(wgpu::PollType::Poll);
        for (buffer, state) in &self.readback {
            if state.load(Ordering::Acquire) == READY {
                let ticks = {
                    let view = buffer.slice(..).get_mapped_range();
                    (u64::from_le_bytes(view[0..8].try_into().unwrap_or_default()), u64::from_le_bytes(view[8..16].try_into().unwrap_or_default()))
                };
                buffer.unmap();
                state.store(FREE, Ordering::Release);
                if ticks.0 != 0 && ticks.1 > ticks.0 {
                    self.latest_ms = Some(((ticks.1 - ticks.0) as f64 * self.period_ns / 1_000_000.0) as f32);
                }
            }
        }
    }
}

/// The figures of the 2D drawings ([`crate::stats::Statistics`]).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DrawingStats {
    /// Drawings alive.
    pub drawings: u32,
    /// Panels showing drawings.
    pub attached: u32,
    /// Redraws in the last frame (0 for a frame in which nothing changed).
    pub rendered: u32,
    /// CPU time recording them, milliseconds.
    pub cpu_ms: f32,
    /// GPU time of the newest frame with redraws whose timing came back, milliseconds (0 before).
    pub gpu_ms: f32,
    /// Redraws so far.
    pub redraws_total: u64,
    /// Bytes of the drawings' panel textures.
    pub texture_bytes: u64,
}

/// The session's 2D drawings (see the module's text).
#[derive(Default)]
pub struct DrawingHost {
    entries: HashMap<Handle, Entry>,
    attachments: HashMap<Handle, Attachment>,
    gpu: Option<GpuContext>,
    /// Where the thread-bound part lives (made at the first use, by the session's kind).
    exec: Option<Executor>,
    /// Whether the session is headless (known from the first command or frame).
    headless: Option<bool>,
    frame: u64,
    stats: DrawingStats,
    /// The live pictures' pixels (their copies, plain data) by the managed side's id.
    lives: HashMap<u64, (u32, u32, Vec<u8>)>,
    /// Counts the writes into live pictures (drawings that show one are drawn again after one).
    live_version: u64,
    /// Lines for the session's log from the last renders.
    pending_logs: Vec<(u64, f64, String)>,
}

/// A view of one layer of a drawing texture (`layers` 1: the whole texture).
fn layer_view(texture: &wgpu::Texture, layer: u32, layers: u32) -> wgpu::TextureView {
    if layers == 1 {
        return texture.create_view(&Default::default());
    }
    texture.create_view(&wgpu::TextureViewDescriptor { label: Some("codebrix-hmd-session stereo panel drawing layer"), dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() })
}

/// What a stereo shift is drawn with now ([`StereoState`]): the separation asked for (NaN: the
/// default) for `first` (and the wipe's `second`), by their layers' parallax, their calibration
/// fitted into `width` x `height`, the panel's geometry and the limits of `work`.
#[allow(clippy::too_many_arguments)]
fn shift_separation(drawings: &mut HashMap<Handle, (u64, Drawing)>, first: Handle, second: Option<Handle>, look: &DrawingLook, width: u32, height: u32, work: &ShiftWork) -> StereoState {
    let Some((_, d)) = drawings.get_mut(&first) else { return StereoState::default() };
    let session = d.session();
    let (cw, _) = session.options().calibration_size;
    let rect = session.get_drawing_rect(width as f32, height as f32);
    let requested = if work.asked.is_nan() { DEFAULT_SEPARATION_FRACTION * cw as f32 } else { work.asked };
    // The parallax range of what is drawn: every layer of both drawings, and the session water's 1.
    let mut range = (0.0f32, 0.0f32);
    let mut take = |p: f32| {
        if p.is_finite() {
            range = (range.0.max(p), range.1.min(p));
        }
    };
    for layer in session.layers() {
        take(layer.parallax());
    }
    if look.refraction.is_some() {
        take(1.0);
    }
    if let Some(Some((_, other))) = second.map(|h| drawings.get_mut(&h)) {
        for layer in other.session().layers() {
            take(layer.parallax());
        }
    }
    let geometry = work.geometry;
    let width_m = geometry.map_or(0.0, |g| g.width);
    // Drawing units to metres on the panel: the drawing rectangle's pixels per calibrated unit,
    // times the panel's metres per texture pixel.
    let metres_per_unit = if cw > 0 && width > 0 { rect.width / cw as f32 * width_m / width as f32 } else { 0.0 };
    let distance = if work.distance_setting > 0.0 { work.distance_setting } else { geometry.map_or(0.0, |g| g.distance) };
    let eyes = geometry.map_or(0.0, |g| g.eye_separation);
    if metres_per_unit <= 0.0 {
        // The panel's size is not known (not shown this frame): no limit can be worked out, so the
        // smaller of the request and the default is drawn.
        let default = DEFAULT_SEPARATION_FRACTION * cw as f32;
        let applied = if requested.abs() <= default { requested } else { default * requested.signum() };
        return StereoState { requested, applied, limited: if applied != requested { limited_by::UNKNOWN_PANEL } else { 0 }, ..StereoState::default() };
    }
    effective_separation(requested, range, metres_per_unit, distance, eyes, work.max_degrees)
}

/// The live picture of `id` on the bound part's thread (made from its pixels' copy when missing).
fn live_picture(made: &mut HashMap<u64, codebrix_hmd_animation::images::LivePicture>, lives: &HashMap<u64, (u32, u32, Vec<u8>)>, id: u64) -> Result<codebrix_hmd_animation::images::LivePicture, String> {
    if let Some(l) = made.get(&id) {
        return Ok(l.clone());
    }
    let (w, h, pixels) = lives.get(&id).ok_or_else(|| format!("live picture {id:#x} was never sent to this session, or was released"))?;
    let live = codebrix_hmd_animation::images::LivePicture::new(*w, *h)?;
    live.write(pixels)?;
    made.insert(id, live.clone());
    Ok(live)
}

/// Reads a blob that names live pictures on the bound part's thread: its live pictures are this
/// session's (`made`, made from `lives` when missing), the rest the uploaded resources.
fn read_live(blob: &[u8], fonts: &FontSet, made: &mut HashMap<u64, codebrix_hmd_animation::images::LivePicture>, lives: &HashMap<u64, (u32, u32, Vec<u8>)>) -> Result<CbdsDrawing, String> {
    let pictures = std::cell::RefCell::new(made);
    crate::drawing_services::read_description_with(blob, fonts, &|slot| {
        if slot.kind == codebrix_hmd_animation::vr::cbds::RESOURCE_LIVE {
            let mut m = pictures.borrow_mut();
            return live_picture(&mut m, lives, slot.handle).map(|l| Some(codebrix_hmd_animation::vr::cbds::ResolvedResource::Picture(l.image_source())));
        }
        Ok(None)
    })
}

/// The looks of an attachment as they are drawn now: a look whose refraction sees LIVE pictures
/// (water following an application's writes) takes its refraction from the refraction description
/// read again on this thread, with the session's live pictures; other looks as they came.
fn live_refraction_looks(spec: &AttachSpec, made: &mut HashMap<u64, codebrix_hmd_animation::images::LivePicture>, lives: &HashMap<u64, (u32, u32, Vec<u8>)>) -> (DrawingLook, DrawingLook) {
    let (mut look, mut second) = (spec.look.clone(), spec.second_look.clone());
    let Some(blob) = &spec.refraction_blob else { return (look, second) };
    // The refraction description has no text: it is read without fonts. A failure leaves the look as it came
    // (its refraction then shows the pictures as they were at the attach).
    if let Ok(read) = read_live(blob, &FontSet::new(), made, lives) {
        for (target, layer) in [(&mut look, spec.refraction_layers[0]), (&mut second, spec.refraction_layers[1])] {
            if layer > 0
                && let Some(r) = read.description.layers.get(usize::from(layer) - 1).and_then(|l| l.refraction.clone())
            {
                target.refraction = Some(r);
            }
        }
    }
    (look, second)
}

/// Makes the retained drawing of `handle` (or replaces its description) on the bound part, at `time`.
#[allow(clippy::too_many_arguments)]
fn make_drawing(bound: &mut Bound, lives: &HashMap<u64, (u32, u32, Vec<u8>)>, handle: Handle, drawing: &Arc<CbdsDrawing>, blob: Option<&[u8]>, fonts: &FontSet, revision: u64, time: f64) -> Result<(), String> {
    let read;
    let drawing = match blob {
        Some(b) => {
            read = read_live(b, fonts, &mut bound.lives, lives).map_err(|why| format!("drawing {:#x}: {why}", handle.0))?;
            &read
        }
        None => drawing.as_ref(),
    };
    let made = match bound.drawings.get_mut(&handle) {
        Some((rev, existing)) if existing.fonts() == fonts => existing.replace(&drawing.description, &drawing.resources).map(|()| *rev = revision),
        _ => Drawing::new(&drawing.description, &drawing.resources, fonts).map(|d| {
            bound.drawings.insert(handle, (revision, d));
        }),
    };
    made.map_err(|why| format!("drawing {:#x}: the committed description could not be made into a drawing (the previous one stays): {why}", handle.0))?;
    if let Some((_, d)) = bound.drawings.get_mut(&handle) {
        d.set_time(time);
    }
    Ok(())
}

impl DrawingHost {
    /// The GPU is up: renders from now on.
    pub fn init_gpu(&mut self, context: &GpuContext) {
        self.gpu = Some(context.clone());
    }

    /// The executor of the thread-bound part (made at the first use: on this thread for a live
    /// session, on a worker thread of its own for a headless one).
    fn exec(&mut self) -> &mut Executor {
        let headless = self.headless.unwrap_or(false);
        self.exec.get_or_insert_with(|| if headless { Executor::Worker(Worker::start()) } else { Executor::Inline(None) })
    }

    /// Whether `h` is one of this session's drawings.
    pub fn exists(&self, h: Handle) -> bool {
        self.entries.contains_key(&h)
    }

    /// Applies a command. An attachment made or remade returns the panel's new texture (the panel
    /// shows it from the next frame); `Err` says why the command failed (the caller reports it as
    /// an event).
    pub fn apply(&mut self, command: DrawingCommand, shared: &Shared) -> Result<Option<ShownDrawing>, String> {
        self.headless.get_or_insert(shared.headless);
        match command {
            DrawingCommand::Create(h) => {
                self.entries.insert(h, Entry { description: None, live_blob: None, revision: 0, clock: Clock::Fixed(0.0), ended: false, redraws: 0 });
                Ok(None)
            }
            DrawingCommand::Scene { handle, drawing, fonts, blob, .. } => {
                let Some(entry) = self.entries.get_mut(&handle) else { return Ok(None) };
                if let Clock::Fixed(t) = &mut entry.clock {
                    *t = drawing.time;
                }
                let time = entry.clock.time();
                let revision = entry.revision + 1;
                self.exec();
                let lives = &self.lives;
                let exec = self.exec.as_mut().expect("made above");
                exec.run(|bound| make_drawing(bound, lives, handle, &drawing, blob.as_deref(), &fonts, revision, time))?;
                let entry = self.entries.get_mut(&handle).expect("checked above");
                entry.description = Some((drawing, fonts));
                entry.live_blob = blob;
                entry.revision = revision;
                shared.mark_ready(handle);
                Ok(None)
            }
            DrawingCommand::Clock { handle, change } => {
                let Some(entry) = self.entries.get_mut(&handle) else { return Ok(None) };
                apply_clock(&mut entry.clock, &change)?;
                entry.ended = false;
                Ok(None)
            }
            DrawingCommand::LiveSet { id, width, height, pixels } => {
                if pixels.len() as u64 != u64::from(width) * u64::from(height) * 4 {
                    return Err(format!("live picture {id:#x}: {} bytes for {width} x {height} pixels", pixels.len()));
                }
                self.lives.insert(id, (width, height, (*pixels).clone()));
                if self.exec.is_some() {
                    self.exec().run(|bound| {
                        bound.lives.remove(&id);
                    });
                }
                self.live_version += 1;
                Ok(None)
            }
            DrawingCommand::LiveWrite { id, region, pixels } => {
                let Some((w, h, copy)) = self.lives.get_mut(&id) else {
                    return Err(format!("live picture {id:#x} was never sent to this session, or was released"));
                };
                let [x, y, rw, rh] = region;
                if rw == 0 || rh == 0 || x.checked_add(rw).is_none_or(|e| e > *w) || y.checked_add(rh).is_none_or(|e| e > *h) || pixels.len() as u64 != u64::from(rw) * u64::from(rh) * 4 {
                    return Err(format!("live picture {id:#x}: the region {x}, {y}, {rw} x {rh} with {} bytes does not fit its {w} x {h} pixels", pixels.len()));
                }
                let row = rw as usize * 4;
                for r in 0..rh as usize {
                    let at = ((y as usize + r) * *w as usize + x as usize) * 4;
                    copy[at..at + row].copy_from_slice(&pixels[r * row..(r + 1) * row]);
                }
                if self.exec.is_some() {
                    self.exec().run(|bound| match bound.lives.get(&id) {
                        Some(live) => live.write_region(codebrix_hmd_animation::Rectangle::new(x as i32, y as i32, rw as i32, rh as i32), &pixels),
                        None => Ok(()),
                    })?;
                }
                self.live_version += 1;
                Ok(None)
            }
            DrawingCommand::LiveRelease(id) => {
                self.lives.remove(&id);
                if self.exec.is_some() {
                    self.exec().run(|bound| {
                        bound.lives.remove(&id);
                    });
                }
                Ok(None)
            }
            DrawingCommand::Attach { panel, spec } => {
                let Some(spec) = spec else {
                    self.attachments.remove(&panel);
                    return Ok(None);
                };
                let mut spec = *spec;
                // A stereo shift of 0 is a mono attachment: one picture, drawn once.
                if matches!(spec.stereo, Some(StereoSpec::Shift { separation: Some(s), .. }) if s == 0.0) {
                    spec.stereo = None;
                }
                let size = (spec.width, spec.height);
                let layers = if spec.is_stereo() { 2 } else { 1 };
                let keep = self.attachments.get(&panel).and_then(|a| a.texture.as_ref()).filter(|(t, _)| (t.width(), t.height(), t.depth_or_array_layers()) == (size.0, size.1, layers)).map(|(t, v)| (t.clone(), v.clone()));
                let fresh = keep.is_none();
                let texture = keep.or_else(|| {
                    self.gpu.as_ref().map(|g| {
                        let t = g.device().create_texture(&wgpu::TextureDescriptor {
                            label: Some(if layers == 2 { "codebrix-hmd-session stereo panel drawing" } else { "codebrix-hmd-session panel drawing" }),
                            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: DRAWING_FORMAT,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        });
                        let v = layer_view(&t, 0, layers);
                        (t, v)
                    })
                });
                let layer_views = texture.as_ref().filter(|_| layers == 2).map(|(t, _)| [layer_view(t, 0, 2), layer_view(t, 1, 2)]);
                let stereo = spec.is_stereo();
                let shown = texture.as_ref().filter(|_| fresh).map(|(t, v)| ShownDrawing { panel, texture: t.clone(), view: v.clone(), size, stereo });
                self.attachments.insert(panel, Attachment { spec, texture, layers: layer_views, drawn: [None, None], clamp_reported: None, stereo_state: None });
                Ok(shown)
            }
        }
    }

    /// A panel shows its own picture again, or was destroyed: it shows no drawing.
    pub fn detach(&mut self, panel: Handle) {
        self.attachments.remove(&panel);
    }

    /// Whether a panel shows a drawing.
    pub fn is_attached(&self, panel: Handle) -> bool {
        self.attachments.contains_key(&panel)
    }

    /// A drawing was destroyed: the panels that showed it (they show nothing now).
    pub fn destroy(&mut self, h: Handle) -> Vec<Handle> {
        if self.entries.remove(&h).is_none() {
            return Vec::new();
        }
        if self.exec.is_some() {
            self.exec().run(|bound| {
                bound.drawings.remove(&h);
            });
        }
        let panels: Vec<Handle> = self.attachments.iter().filter(|(_, a)| a.spec.drawings().contains(&h)).map(|(p, _)| *p).collect();
        for p in &panels {
            self.attachments.remove(p);
        }
        panels
    }

    /// Once per frame, after the commands: the clocks advance by `dt`, every drawing is brought to
    /// its time, its cues become events, and the clocks are published.
    pub fn advance(&mut self, dt: f64, frame: u64, time: f64, shared: &Shared) {
        self.headless.get_or_insert(shared.headless);
        self.frame = frame;
        let mut events = Vec::new();
        // Stereo pairs whose eyes keep one time: the right eye's drawings take the left's clocks
        // (after these advance; they do not advance on their own).
        let mut follows: Vec<(Handle, Handle)> = Vec::new();
        for a in self.attachments.values() {
            if let Some(StereoSpec::Pair { right, right_second, clocks_together: true }) = &a.spec.stereo {
                follows.push((a.spec.drawing, *right));
                if let (Some((second, _)), Some(right_second)) = (&a.spec.wipe, right_second) {
                    follows.push((*second, *right_second));
                }
            }
        }
        for (h, entry) in self.entries.iter_mut() {
            if follows.iter().any(|(_, f)| f == h) {
                continue;
            }
            if let Clock::Playback(p) = &mut entry.clock {
                p.advance(dt.max(0.0));
                if p.is_at_end() && !p.is_looping() && !p.is_playing() {
                    if !entry.ended {
                        entry.ended = true;
                        events.push((*h, PLAYBACK_ENDED, String::new()));
                    }
                } else {
                    entry.ended = false;
                }
            }
        }
        for (leader, follower) in &follows {
            if leader == follower {
                continue;
            }
            if let Some(clock) = self.entries.get(leader).map(|e| e.clock.clone())
                && let Some(f) = self.entries.get_mut(follower)
            {
                f.clock = clock;
                f.ended = false;
            }
        }
        // Every drawing with a description, at its clock's time (with what it takes to make it again
        // should the bound part not have it: a live frame loop that moved thread).
        let wanted: Vec<(Handle, f64, u64, Arc<CbdsDrawing>, FontSet, Option<Arc<[u8]>>)> =
            self.entries.iter().filter_map(|(h, e)| e.description.as_ref().map(|(d, f)| (*h, e.clock.time(), e.revision, d.clone(), f.clone(), e.live_blob.clone()))).collect();
        if !wanted.is_empty() {
            self.exec();
            let lives = &self.lives;
            let exec = self.exec.as_mut().expect("made above");
            let (cues, reports, failures) = exec.run(|bound| {
                let (mut cues, mut reports, mut failures) = (Vec::new(), Vec::new(), Vec::new());
                for (h, t, revision, description, fonts, blob) in &wanted {
                    if !bound.drawings.contains_key(h)
                        && let Err(why) = make_drawing(bound, lives, *h, description, blob.as_deref(), fonts, *revision, *t)
                    {
                        failures.push((*h, why));
                        continue;
                    }
                    if let Some((_, d)) = bound.drawings.get_mut(h) {
                        d.set_time(*t);
                        for e in d.take_events() {
                            match e {
                                DrawingEvent::CueEntered(name) => cues.push((*h, CUE_ENTERED, name)),
                                DrawingEvent::CueLeft(name) => cues.push((*h, CUE_LEFT, name)),
                                DrawingEvent::PlaybackEnded => {}
                            }
                        }
                        for line in d.take_reports() {
                            reports.push((*h, line));
                        }
                    }
                }
                (cues, reports, failures)
            });
            events.extend(cues);
            for (h, line) in reports {
                shared.log(crate::events::level::WARNING, frame, time, &format!("drawing {:#x}: {line}", h.0));
            }
            for (h, why) in failures {
                shared.events.push(Event { handle: h.0, ..Event::new(EventKind::ResourceFailed, frame, time) }.text(&format!("drawing {:#x} could not be made again: {why}", h.0)));
            }
        }
        for (h, kind, text) in events {
            shared.events.push(Event { handle: h.0, i0: kind, ..Event::new(EventKind::DrawingCue, frame, time) }.text(&text));
        }
        let clocks = self
            .entries
            .iter()
            .map(|(h, e)| {
                let (playback, playing, at_end) = match &e.clock {
                    Clock::Fixed(_) => (false, false, false),
                    Clock::Playback(p) => (true, p.is_playing(), p.is_at_end()),
                };
                (*h, ClockOut { time: e.clock.time(), playback, playing, at_end, frame, redraws: e.redraws })
            })
            .collect();
        *shared.drawing_clocks.lock().unwrap_or_else(|e| e.into_inner()) = clocks;
        self.stats.drawings = self.entries.len() as u32;
        self.stats.attached = self.attachments.len() as u32;
    }

    /// Draws every attachment whose panel is shown (`shown`) and whose drawings changed into its
    /// panel's texture, in one command buffer submitted now (before the eyes'). A stereo
    /// attachment's pictures are drawn into its texture's two layers: a pair's each when its own
    /// drawings changed, a shift's both when its drawing changed (`geometry`: the shown panels'
    /// width and distance for the comfort limit).
    pub fn render(&mut self, shown: &HashSet<Handle>, geometry: &HashMap<Handle, PanelGeometry>) -> DrawingStats {
        self.stats.rendered = 0;
        self.stats.cpu_ms = 0.0;
        self.stats.texture_bytes = self.attachments.values().map(|a| u64::from(a.spec.width) * u64::from(a.spec.height) * 4 * if a.spec.is_stereo() { 2 } else { 1 }).sum();
        let Some(gpu) = self.gpu.clone() else { return self.stats };
        let begun = Instant::now();
        // What needs drawing.
        let mut work: Vec<Work> = Vec::new();
        for (panel, a) in &self.attachments {
            if !shown.contains(panel) {
                continue;
            }
            let Some((_, view)) = a.texture.as_ref() else { continue };
            let key = |h: Handle| self.entries.get(&h).filter(|e| e.description.is_some()).map(|e| (e.revision, e.clock.time().to_bits()));
            let live = |h: Handle| self.entries.get(&h).is_some_and(|e| e.live_blob.is_some());
            let live_key = if a.spec.drawings().into_iter().any(live) || a.spec.refraction_blob.is_some() { self.live_version } else { 0 };
            // The key of a picture drawn from `first` (and the wipe's `second`): None when a drawing has no description yet.
            let picture = |first: Handle, second: Option<Handle>, extra: (u32, u32)| -> Option<DrawnKey> {
                let f = key(first)?;
                let s = match second {
                    Some(h) => key(h)?,
                    None => (0, 0),
                };
                Some(([f, s], live_key, extra))
            };
            let wipe = a.spec.wipe.clone();
            let second = wipe.as_ref().map(|w| w.0);
            match &a.spec.stereo {
                None => {
                    let Some(now) = picture(a.spec.drawing, second, (0, 0)) else { continue };
                    if a.drawn[0] != Some(now) {
                        work.push(Work { panel: *panel, eye: 0, key: now, view: view.clone(), first: a.spec.drawing, second: wipe, spec: a.spec.clone(), shift: None });
                    }
                }
                Some(StereoSpec::Pair { right, right_second, .. }) => {
                    let Some(layers) = &a.layers else { continue };
                    let eyes = [(a.spec.drawing, wipe.clone()), (*right, wipe.as_ref().and_then(|w| right_second.map(|r| (r, w.1.clone()))))];
                    for (eye, (first, second)) in eyes.into_iter().enumerate() {
                        let Some(now) = picture(first, second.as_ref().map(|w| w.0), (0, 0)) else { continue };
                        if a.drawn[eye] != Some(now) {
                            work.push(Work { panel: *panel, eye, key: now, view: layers[eye].clone(), first, second, spec: a.spec.clone(), shift: None });
                        }
                    }
                }
                Some(StereoSpec::Shift { separation, viewing_distance, max_disparity_degrees }) => {
                    let Some(layers) = &a.layers else { continue };
                    let asked = separation.map_or(f32::NAN, |s| s);
                    // (The settings are in the attachment; a new attachment draws again.)
                    let Some(now) = picture(a.spec.drawing, second, (asked.to_bits(), viewing_distance.to_bits() ^ max_disparity_degrees.map_or(u32::MAX, f32::to_bits).rotate_left(16))) else { continue };
                    if a.drawn[0] != Some(now) || a.drawn[1] != Some(now) {
                        for eye in 0..2 {
                            let shift = ShiftWork { sign: if eye == 0 { -1.0 } else { 1.0 }, asked, distance_setting: *viewing_distance, max_degrees: *max_disparity_degrees, geometry: geometry.get(panel).copied() };
                            work.push(Work { panel: *panel, eye, key: now, view: layers[eye].clone(), first: a.spec.drawing, second: wipe.clone(), spec: a.spec.clone(), shift: Some(shift) });
                        }
                    }
                }
            }
        }
        if work.is_empty() {
            return self.stats;
        }
        let frame = self.frame;
        self.exec();
        let lives = &self.lives;
        let exec = self.exec.as_mut().expect("made above");
        let (drawn, gpu_ms, states) = exec.run(|bound| {
            bound.ensure_renderer(&gpu);
            let Bound { renderer, timer, drawings, scene, lives: bound_lives } = bound;
            let renderer = renderer.as_mut().expect("made above");
            let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("codebrix-hmd-session 2D drawings") });
            if let Some(t) = timer.as_ref() {
                t.mark(&mut encoder, 0);
            }
            renderer.begin_frame(frame);
            let mut drawn = Vec::new();
            let mut states = Vec::new();
            for w in work {
                let Work { panel, eye, key, view, first, second, spec, shift } = w;
                let (width, height) = (spec.width, spec.height);
                {
                    let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("codebrix-hmd-session panel drawing clear"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }
                // The looks' refractions that see LIVE pictures, read on this thread with the session's own.
                let (mut look, mut second_look) = live_refraction_looks(&spec, bound_lives, lives);
                // One eye of a stereo shift: the view stepped sideways by half the separation in use.
                if let Some(shift) = &shift {
                    let state = shift_separation(drawings, first, second.as_ref().map(|s| s.0), &look, width, height, shift);
                    look.eye_shift = shift.sign * state.applied * 0.5;
                    second_look.eye_shift = look.eye_shift;
                    if eye == 1 {
                        states.push((panel, state));
                    }
                }
                scene.reset();
                match &second {
                    None => {
                        let Some((_, d)) = drawings.get_mut(&first) else { continue };
                        d.session().render_with(scene, width, height, &look);
                    }
                    Some((other, wipe)) => {
                        let [Some((_, a)), Some((_, b))] = drawings.get_disjoint_mut([&first, other]) else { continue };
                        let (s1, s2) = (a.session(), b.session());
                        wipe.render_sessions(scene, width, height, (s1, &look), (s2, &second_look));
                    }
                }
                renderer.render(&gpu, &mut encoder, &view, width, height, scene);
                drawn.push((panel, eye, key, first, second.map(|s| s.0)));
            }
            let copied = timer.as_ref().and_then(|t| {
                t.mark(&mut encoder, 1);
                t.finish(&mut encoder)
            });
            gpu.queue().submit([encoder.finish()]);
            let mut gpu_ms = None;
            if let Some(t) = timer.as_mut() {
                t.submitted(gpu.device(), copied);
                gpu_ms = t.latest_ms;
            }
            (drawn, gpu_ms, states)
        });
        if let Some(ms) = gpu_ms {
            self.stats.gpu_ms = ms;
        }
        for (panel, eye, key, first, second) in &drawn {
            if let Some(a) = self.attachments.get_mut(panel) {
                a.drawn[*eye] = Some(*key);
            }
            for h in std::iter::once(*first).chain(*second) {
                if let Some(e) = self.entries.get_mut(&h) {
                    e.redraws += 1;
                }
            }
        }
        // What each stereo shift was drawn with is kept (published by the session); a separation
        // scaled down by a limit is said once in the log (each new value).
        for (panel, mut state) in states {
            state.frame = self.frame;
            if let Some(a) = self.attachments.get_mut(&panel) {
                if state.limited != 0 && a.clamp_reported != Some(state.applied.to_bits()) {
                    a.clamp_reported = Some(state.applied.to_bits());
                    let why = match state.limited {
                        limited_by::EYE_SEPARATION => format!("behind the surface at most the eye separation, {:.0} mm", state.eye_separation * 1000.0),
                        limited_by::ANGLE => format!("at most {} degrees of disparity at {:.2} m", state.max_disparity_degrees, state.distance),
                        _ => "the panel's size not known when drawn: the default".to_string(),
                    };
                    self.pending_logs.push((self.frame, 0.0, format!("stereo panel {:#x}: eye separation {:.3} drawing units asked for, drawn with {:.3} ({why})", panel.0, state.requested, state.applied)));
                }
                a.stereo_state = Some(state);
            }
        }
        self.stats.rendered = drawn.len() as u32;
        self.stats.redraws_total += drawn.len() as u64;
        self.stats.cpu_ms = begun.elapsed().as_secs_f32() * 1000.0;
        self.stats
    }

    /// What a panel's stereo shift was last drawn with (None: not a stereo shift, or not drawn yet).
    pub fn stereo_state(&self, panel: Handle) -> Option<StereoState> {
        self.attachments.get(&panel).and_then(|a| a.stereo_state)
    }

    /// The lines the last renders want logged (a separation scaled down by a limit).
    pub fn take_logs(&mut self) -> Vec<String> {
        self.pending_logs.drain(..).map(|(_, _, l)| l).collect()
    }

    /// The figures now.
    pub fn stats(&self) -> DrawingStats {
        self.stats
    }
}

/// Applies a clock change (see [`clock_bits`]).
fn apply_clock(clock: &mut Clock, c: &ClockChange) -> Result<(), String> {
    use clock_bits::*;
    if c.mask & FIXED != 0 {
        if !c.time.is_finite() {
            return Err(format!("a drawing's fixed time must be finite (it was {})", c.time));
        }
        *clock = Clock::Fixed(c.time);
    }
    if c.mask & PLAYBACK != 0 {
        let same = matches!(clock, Clock::Playback(p) if p.duration() == c.duration && p.timeline().frames_per_second() == c.frames_per_second);
        if !same {
            let mut p = PlaybackController::with_duration(c.duration, c.frames_per_second)?;
            p.seek(clock.time());
            *clock = Clock::Playback(p);
        }
    }
    let Clock::Playback(p) = clock else {
        if c.mask & (SPEED | LOOPING | MAX_STEP | SEEK | PLAYING) != 0 {
            return Err("the drawing's clock is fixed: make it a playback first (playback controls need a PlaybackController)".to_string());
        }
        return Ok(());
    };
    if c.mask & SPEED != 0 && !p.set_speed(c.speed) {
        return Err(format!("a playback's speed must be finite (it was {})", c.speed));
    }
    if c.mask & LOOPING != 0 {
        p.set_is_looping(c.looping);
    }
    if c.mask & MAX_STEP != 0 && !p.set_max_step(c.max_step) {
        return Err(format!("a playback's largest step must be finite and above 0 (it was {})", c.max_step));
    }
    if c.mask & SEEK != 0 {
        if !c.time.is_finite() {
            return Err(format!("a seek target must be finite (it was {})", c.time));
        }
        p.seek(c.time);
    }
    if c.mask & PLAYING != 0 {
        if c.playing {
            p.play();
        } else {
            p.pause();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(mask: u32) -> ClockChange {
        ClockChange { mask, time: 0.0, playing: false, speed: 1.0, looping: false, max_step: 0.1, duration: 4.0, frames_per_second: 30.0 }
    }

    #[test]
    fn a_playback_clock_plays_seeks_loops_and_keeps_its_timeline() {
        let mut clock = Clock::Fixed(1.5);
        apply_clock(&mut clock, &change(clock_bits::PLAYBACK)).unwrap();
        // The controller starts where the fixed clock was.
        assert_eq!(clock.time(), 1.5);
        apply_clock(&mut clock, &ClockChange { playing: true, ..change(clock_bits::PLAYING) }).unwrap();
        let Clock::Playback(p) = &mut clock else { panic!("a playback") };
        assert!(p.is_playing());
        p.advance(1.0 / 90.0);
        assert!((p.time() - (1.5 + 1.0 / 90.0)).abs() < 1e-9);
        // The same timeline keeps the controller (and its state).
        apply_clock(&mut clock, &change(clock_bits::PLAYBACK)).unwrap();
        let Clock::Playback(p) = &clock else { panic!("a playback") };
        assert!(p.is_playing());
        apply_clock(&mut clock, &ClockChange { time: 3.0, looping: true, ..change(clock_bits::SEEK | clock_bits::LOOPING) }).unwrap();
        let Clock::Playback(p) = &mut clock else { panic!("a playback") };
        assert_eq!(p.time(), 3.0);
        p.advance(0.1);
        p.advance(0.1);
        assert!(p.time() > 3.0);
        for _ in 0..20 {
            p.advance(0.1);
        }
        assert!(p.time() < 4.0 && p.is_playing(), "looped round");
        // Back to a fixed time.
        apply_clock(&mut clock, &ClockChange { time: 0.25, ..change(clock_bits::FIXED) }).unwrap();
        assert!(matches!(clock, Clock::Fixed(t) if t == 0.25));
    }

    #[test]
    fn playback_controls_on_a_fixed_clock_and_bad_values_are_refused() {
        let mut clock = Clock::Fixed(0.0);
        assert!(apply_clock(&mut clock, &change(clock_bits::SPEED)).is_err());
        assert!(apply_clock(&mut clock, &ClockChange { time: f64::NAN, ..change(clock_bits::FIXED) }).is_err());
        assert!(apply_clock(&mut clock, &ClockChange { duration: -1.0, ..change(clock_bits::PLAYBACK) }).is_err());
        apply_clock(&mut clock, &change(clock_bits::PLAYBACK)).unwrap();
        assert!(apply_clock(&mut clock, &ClockChange { max_step: 0.0, ..change(clock_bits::MAX_STEP) }).is_err());
    }

    #[test]
    fn a_thread_bound_value_is_reached_only_on_its_thread() {
        let mut b = ThreadBound::new(std::rc::Rc::new(5));
        assert_eq!(**b.get_mut().unwrap(), 5);
        let moved = std::thread::spawn(move || {
            let mut b = b;
            assert!(b.get_mut().is_none());
            b
        })
        .join()
        .unwrap();
        let mut moved = moved;
        assert_eq!(**moved.get_mut().unwrap(), 5);
    }
}
