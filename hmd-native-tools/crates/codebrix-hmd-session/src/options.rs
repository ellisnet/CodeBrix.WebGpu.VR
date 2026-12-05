//! What a session is opened with ([`SessionOptions`], [`HeadlessOptions`]) and the settings
//! that may change while it runs ([`RuntimeSettings`]).
//!
//! Units: metres, seconds, milliseconds where a name says `_ms`, millimetres where it says
//! `_mm`. The defaults are the runtime's, with a dynamic render scale.

use std::path::PathBuf;
use std::time::Duration;

use codebrix_hmd_display::{DistortionMethod, ModeRequest};
use codebrix_hmd_runtime::scale::{DEFAULT_DYNAMIC, DynamicScale};
use codebrix_hmd_runtime::settings::{EYE_SEPARATION_RANGE_MM, EyeSeparation, Settings};
use codebrix_hmd_runtime::{RenderScale, RuntimeArgs};

use crate::commands::DEFAULT_QUEUE_BYTES;

/// Settings the session can change while it runs (`cbhmd_settings_get/set`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuntimeSettings {
    /// The eye separation for the stereo views.
    pub eye_separation: EyeSeparation,
    /// The eye resolution: fixed or following the GPU time.
    pub render_scale: RenderScale,
    /// Late latching margin (`None`: off): the lens correction is submitted, with the newest
    /// head orientation, this long before the frame's vblank (see
    /// `codebrix_hmd_runtime::args::DEFAULT_LATE_LATCH` for the default and how it was chosen;
    /// a slower GPU needs a larger margin).
    pub late_latch: Option<Duration>,
    /// The lens correction method.
    pub distortion: DistortionMethod,
    /// Reproject with the newest orientation just before presenting (in the lens correction).
    pub reproject: bool,
    /// Recentre when the headset is put on.
    pub recentre_on_put_on: bool,
    /// HOLD TO STRAIGHTEN.
    pub hold_to_straighten: bool,
    /// STRAIGHTEN ON RETURN.
    pub straighten_on_return: bool,
    /// Both eyes in ONE pass (multiview): 0 automatic (the graphics crate's measured policy:
    /// heavy geometry, not on the HDR path), 1 off, 2 on whenever the frame allows it (never
    /// with water or on the HDR path); used only where the device has multiview. It may change
    /// while the session runs.
    pub multiview: u8,
}

/// The multiview setting a session opens with unless told otherwise: AUTOMATIC (0). CHOSEN on
/// what was OBSERVED on the development machine's GPU: with it the forest sample drew about
/// 0.7 ms and a temple 1.2 to 1.6 ms faster, light scenes no slower than about 0.1 ms, with
/// identical pictures.
pub const DEFAULT_MULTIVIEW: u8 = 0;

impl RuntimeSettings {
    /// Which differences between `self` (in force) and `wanted` this build can apply while
    /// the session runs: the eye separation, recentring on put-on and multiview are applied at once;
    /// every other setting is fixed when the session opens. Returns the name of the first
    /// setting that cannot change now, if any.
    pub fn unchangeable_difference(&self, wanted: &RuntimeSettings) -> Option<&'static str> {
        if self.render_scale != wanted.render_scale {
            Some("render scale")
        } else if self.late_latch != wanted.late_latch {
            Some("late latch")
        } else if self.distortion != wanted.distortion {
            Some("lens correction method")
        } else if self.reproject != wanted.reproject {
            Some("reprojection")
        } else if self.hold_to_straighten != wanted.hold_to_straighten {
            Some("hold to straighten")
        } else if self.straighten_on_return != wanted.straighten_on_return {
            Some("straighten on return")
        } else {
            None
        }
    }

    /// Checks the values: an error names the first one out of range.
    pub fn validate(&self) -> Result<(), String> {
        if let EyeSeparation::Fixed(m) = self.eye_separation {
            let mm = m * 1000.0;
            if !EYE_SEPARATION_RANGE_MM.contains(&mm) {
                return Err(format!("eye separation {mm} mm is outside {}..={} mm", EYE_SEPARATION_RANGE_MM.start(), EYE_SEPARATION_RANGE_MM.end()));
            }
        }
        match self.render_scale {
            RenderScale::Fixed(s) if !(0.25..=2.0).contains(&s) => return Err(format!("render scale {s} is outside 0.25..=2")),
            RenderScale::Dynamic(d) if !(0.25 <= d.min && d.min <= d.start && d.start <= d.max && d.max <= 2.0 && d.target_ms > 0.0) => {
                return Err(format!("dynamic render scale {}..{} starting at {} with a target of {} ms is not valid (0.25 <= min <= start <= max <= 2, target above 0)", d.min, d.max, d.start, d.target_ms));
            }
            _ => {}
        }
        if self.late_latch.is_some_and(|l| l > Duration::from_millis(11)) {
            return Err("late latch must be at most 11 ms (one refresh at 90 Hz)".into());
        }
        if self.multiview > 2 {
            return Err(format!("multiview {} must be 0 (automatic), 1 (off) or 2 (on)", self.multiview));
        }
        Ok(())
    }
}

/// How a live session is opened (`CbhmdSessionOptions`).
#[derive(Debug, Clone, PartialEq)]
pub struct SessionOptions {
    /// The run-time-changeable settings' starting values.
    pub settings: RuntimeSettings,
    /// Track the head's position with the cameras (else rotation only).
    pub position_tracking: bool,
    /// Use the motion controllers.
    pub controllers: bool,
    /// What the application uses the controllers for (the rule: no alignment at all, or
    /// alignment WITH the ghosts - never alignment without them; see
    /// [`codebrix_hmd_runtime::ControllerUse`]). Tracked (the default): parked until a menu tap,
    /// their LEDs tracked by the cameras (with position tracking on), the taps judged and the
    /// ghosts always drawn. Inputs only: buttons and sticks from the moment they connect, no pose,
    /// nothing parked, nothing drawn, their LEDs not tracked.
    pub controller_use: codebrix_hmd_runtime::ControllerUse,
    /// At an accepted menu tap, take the heading from the cameras.
    pub tap_heading_from_cameras: bool,
    /// Samples per pixel of the scene (1, or 4 for 4x MSAA).
    pub msaa: u8,
    /// The most anisotropic filtering of textures (1 off, up to 16).
    pub max_anisotropy: u8,
    /// The eye height the floor is calibrated to, metres.
    pub calibrated_eye_height: f32,
    /// The panel mode (`None`: the profile's native mode).
    pub mode: Option<ModeRequest>,
    /// The command queue's capacity, bytes.
    pub queue_bytes: u64,
    /// Where logs and recordings go (`None`: the per-user captures folder decided at run
    /// time, never inside a repository).
    pub output_folder: Option<PathBuf>,
    /// Record the session under this name (`None`: no recording).
    pub record: Option<String>,
    /// With a recording: camera frames only for the first this many minutes (`None`: all).
    pub record_minutes: Option<f64>,
    /// With a recording: keep one room frame set in this many (0 none, 1 all).
    pub record_room_every: u32,
    /// Open with the loading display up (`None`: the world from the first frame): its first frame
    /// is already the complete loading field ([`crate::loading`]), so nothing of a world that is not
    /// loaded yet is ever seen.
    pub loading_at_start: Option<crate::loading::LoadingOptions>,
    /// The font of the library's own text from the session's FIRST frame (`None`: the built-in dot
    /// font until the application sets one): the same as a `Command::InterfaceFont` sent before
    /// anything else, so a session opened with the loading display up shows its line in this font
    /// from the start.
    pub interface_font: Option<codebrix_hmd_runtime::LetteringRef>,
}

/// The default seated/standing eye height the floor is calibrated to, metres (the forest
/// game's standing default).
pub const DEFAULT_EYE_HEIGHT: f32 = 1.6;

impl Default for SessionOptions {
    /// The runtime's built-in defaults (not its settings file) with a dynamic render scale (0.7
    /// to 1.4, starting at 1.0, holding 4.6 ms of GPU time), late latch 5.5 ms, the eye
    /// separation following the lenses, the head's position tracked by the cameras, the
    /// controllers on in TRACKED use (so their LEDs are tracked by the cameras too: see
    /// [`SessionOptions::runtime_args`]), everything of the activation flow on.
    fn default() -> Self {
        let base = RuntimeArgs::from_settings(&Settings::default());
        Self {
            settings: RuntimeSettings {
                eye_separation: base.eye_separation,
                render_scale: RenderScale::Dynamic(DEFAULT_DYNAMIC),
                late_latch: base.late_latch,
                distortion: base.distortion,
                reproject: base.reproject,
                recentre_on_put_on: base.recentre_on_put_on,
                hold_to_straighten: base.hold_to_straighten,
                straighten_on_return: base.straighten_on_return,
                multiview: DEFAULT_MULTIVIEW,
            },
            position_tracking: base.position,
            controllers: base.controllers,
            controller_use: codebrix_hmd_runtime::ControllerUse::Tracked,
            tap_heading_from_cameras: base.tap_heading_from_cameras,
            msaa: 1,
            max_anisotropy: 1,
            calibrated_eye_height: DEFAULT_EYE_HEIGHT,
            mode: None,
            queue_bytes: DEFAULT_QUEUE_BYTES,
            output_folder: None,
            record: None,
            record_minutes: base.record_minutes,
            record_room_every: base.record_room_every,
            loading_at_start: None,
            interface_font: None,
        }
    }
}

impl SessionOptions {
    /// The runtime's arguments for these options (no session log: the library must not take
    /// over the process's standard output; no time limit).
    pub fn runtime_args(&self) -> RuntimeArgs {
        let mut a = RuntimeArgs::from_settings(&Settings::default());
        a.scale = self.settings.render_scale;
        a.reproject = self.settings.reproject;
        a.mode = self.mode.clone();
        a.distortion = self.settings.distortion;
        a.late_latch = self.settings.late_latch;
        a.eye_separation = self.settings.eye_separation;
        a.recentre_on_put_on = self.settings.recentre_on_put_on;
        a.position = self.position_tracking;
        a.controllers = self.controllers;
        // The controllers' LEDs are tracked exactly when they are aligned (tracked use) and the
        // cameras run: their taps are then judged and their ghosts drawn.
        a.controller_positions = self.controller_use == codebrix_hmd_runtime::ControllerUse::Tracked && self.position_tracking;
        a.tap_heading_from_cameras = self.tap_heading_from_cameras;
        a.hold_to_straighten = self.settings.hold_to_straighten;
        a.straighten_on_return = self.settings.straighten_on_return;
        a.record = self.record.clone();
        a.record_minutes = self.record_minutes;
        a.record_room_every = self.record_room_every;
        a.session_log = false;
        a
    }

    /// Checks the values.
    pub fn validate(&self) -> Result<(), String> {
        self.settings.validate()?;
        if let Some(l) = &self.loading_at_start {
            l.validate()?;
        }
        if !(0.5..=2.5).contains(&self.calibrated_eye_height) {
            return Err(format!("calibrated eye height {} m is outside 0.5..=2.5 m", self.calibrated_eye_height));
        }
        if !matches!(self.msaa, 1 | 4) {
            return Err(format!("msaa {} must be 1 or 4", self.msaa));
        }
        if let Some(name) = &self.record
            && (name.is_empty() || name.contains('/') || name.starts_with('.'))
        {
            return Err(format!("recording name \"{name}\" must be a plain folder name"));
        }
        Ok(())
    }
}

/// The optics a headless session draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlessOptics {
    /// The profile's calibration (inline, or a stored calibration of the model in the
    /// captures folder).
    Profile,
    /// Made-up optics (`codebrix_hmd_runtime::offscreen::synthetic_optics`), for tests on
    /// machines that hold no calibration.
    Synthetic,
}

/// How a headless session is opened (`CbhmdHeadlessOptions`).
#[derive(Debug, Clone, PartialEq)]
pub struct HeadlessOptions {
    /// Render on a GPU (opened without any display); false: everything but rendering.
    pub gpu: bool,
    /// Time each frame's eye passes on the GPU.
    pub gpu_timing: bool,
    /// The eye image size at render scale 1 (`None`: the profile's panel half).
    pub eye_size: Option<(u32, u32)>,
    /// A fixed render scale.
    pub render_scale: f32,
    /// The simulated frame rate, Hz (each step advances exactly one period).
    pub frame_rate: f64,
    /// The optics.
    pub optics: HeadlessOptics,
    /// The rest (eye height, queue size, activation and settings).
    pub base: SessionOptions,
}

impl Default for HeadlessOptions {
    /// No GPU, the profile's panel half at a fixed scale of 0.7, 90 Hz, synthetic optics.
    fn default() -> Self {
        Self { gpu: false, gpu_timing: false, eye_size: None, render_scale: 0.7, frame_rate: 90.0, optics: HeadlessOptics::Synthetic, base: SessionOptions::default() }
    }
}

impl HeadlessOptions {
    /// Checks the values.
    pub fn validate(&self) -> Result<(), String> {
        self.base.validate()?;
        if !(0.25..=2.0).contains(&self.render_scale) {
            return Err(format!("render scale {} is outside 0.25..=2", self.render_scale));
        }
        if !(10.0..=1000.0).contains(&self.frame_rate) {
            return Err(format!("frame rate {} Hz is outside 10..=1000", self.frame_rate));
        }
        if let Some((w, h)) = self.eye_size
            && (w == 0 || h == 0 || w > 8192 || h > 8192)
        {
            return Err(format!("eye size {w}x{h} must be 1..=8192 pixels each way"));
        }
        Ok(())
    }
}

/// The runtime's default dynamic render scale, for the C interface's defaults.
pub fn default_dynamic() -> DynamicScale {
    DEFAULT_DYNAMIC
}
