//! Head-tracked, lens-corrected stereo demo on the headset.
//!
//! Opens the headset (motion sensor and calibration), sends it the screens-on command (the
//! 2017 Samsung HMD Odyssey's panels light whenever a video signal arrives, so on that
//! model the command may do nothing and is not needed; the outcome is only printed), starts
//! head tracking, leases the headset's panel and renders a room-scale scene for a fixed
//! time, printing a status line every second and a summary at the end.
//!
//! Always time-limited (`--seconds`, default 60, at most 3600), and a watchdog ends the
//! process if a frame hangs.
//!
//! Extra modes for checking the system without anyone wearing the headset:
//! * `--selftest DIR` replaces the motion sensor with a scripted motion (turns of 90
//!   degrees, a look up, then fixed head orientations with reprojection probes) and
//!   captures the presented panel image at known orientations into DIR. The headset must be
//!   connected (its calibration is read and its panel is driven) but nobody need wear it.
//!   Each capture is printed with a line saying what it should show ([`PROBES`]: the red N
//!   wall at yaw 0, the yellow W wall after turning left, ..., and three reprojection
//!   probes); a good run is one whose PPM files show exactly that;
//! * `--benchmark` cycles through render scales and both lens-correction methods (6 s
//!   each) and prints the GPU time and missed refreshes of each as a table at the end;
//!   wearing the headset is optional.
//!
//! Head position (on unless `--no-position` or the settings file switch it off): the
//! headset's cameras and motion sensor are read by one owner (`codebrix-hmd-tracking`): the motion
//! samples drive the same orientation filter and prediction as without it (which takes the
//! tracker's gyroscope bias over while the tracker tracks well, so the heading does not
//! drift), the visual-inertial tracker runs on its own thread, and the
//! head position comes from the pose fusion (smooth, corrections fed in at a bounded rate,
//! frozen when the tracker loses it; in a room too dark for the cameras it stays at the
//! origin and only the orientation is tracked). If the cameras cannot be started at all,
//! the demo continues with rotation only (unless `--position` or `--record` asked for
//! them explicitly). A coloured lamp low in view shows the tracker's
//! state (blue initialising, green tracking, amber degraded, red blinking lost); the orange
//! square on the floor marks the position origin. `--record NAME` records the session's
//! sensor data to `captures/NAME` for replay through the same code (`hmd-tool track`).
//!
//! Two distances are kept apart: the **lens separation** is where the headset's IPD dial
//! has put the lenses (and, on the Samsung HMD Odyssey, their screens); the **eye separation** is the
//! distance between the viewer's eyes used for the stereo view transforms. The eye
//! separation follows the lens separation unless `--ipd` or the settings file sets it.
//!
//! Frame timing on a busy machine: the render thread and the motion sensor's reader ask
//! for a short scheduler time slice (they then get a CPU as soon as they wake, even when
//! other programs keep every CPU busy; a priority raise is used too where the system
//! allows it), and the recorder's writer runs at the lowest priority. The status line
//! says how many CPUs other programs kept busy each second, and the summary gives each
//! thread's CPU use and its wait for a CPU, so that missed refreshes can be traced to their
//! cause.
//!
//! Motion controllers (on unless `--no-controllers` or the settings file switch them off):
//! `codebrix-hmd-tracking`'s controller manager watches for the Bluetooth controllers about once a
//! second, reads each one's calibration off the render thread, tracks its rotation and
//! drops it when it is switched off; the scene draws each one (see [`controller_model`])
//! with a pointing ray and pointing targets. A menu-button tap aligns a controller's
//! heading with the head's (with LED position tracking on, the cameras judge the tap first:
//! the menu button alignment rule, see `codebrix_hmd_tracking::controllers`); recentring
//! the head turns the controllers with it (see [`controllers`]). `--selftest` uses two
//! scripted controllers instead.
//! `--selftest-offscreen DIR` checks the controllers and the scene without the headset:
//! nothing of the headset is opened and nothing is shown (see [`offscreen`]).
//!
//! Controller positions (off by default in the demo, which draws rotation-only
//! controllers at a stand-in place; on with `--controller-position` or the settings file,
//! when controllers are used and the head's position is tracked): the controllers'
//! LEDs are found in the camera frames (`--controller-frames room|short|both`; short, the
//! default, and both run the cameras at 90 frames per second with the controller frames
//! exposed by `--controller-exposure US` and `--controller-gain G`, which never reach the
//! head tracker, and the LEDs pulsing in step with them (each controller's phase found by
//! its loop); room uses the head tracker's frames at 30 per second), on a thread of its
//! own (`codebrix-hmd-tracking`'s `controller_position`); once a controller is aligned by its menu tap
//! (only a tap un-parks it; the cameras judge the tap and, at an accepted tap, give the
//! heading; an active controller's heading is also straightened from the cameras when it is
//! held still at its alignment place or comes back into view after missing a while: the
//! menu button alignment rule's three forms), it is drawn solid where its LEDs put it, with
//! the rotation from its motion sensor. While a controller is parked its "ghost" (where the
//! cameras see it; always - `ghost_controllers` false is refused) is drawn see-through, and its
//! arrow turns green while a tap would count. Every tuning value is in the settings file's
//! `controller_tracking` object. `--record NAME` also writes the
//! controllers' raw reports to `captures/NAME-controllers.txt`, so that the session can be
//! replayed through the same code (`hmd-tool controller-live`), and, with the LED sync on,
//! the sync loops' history to `captures/NAME-sync.txt` (`codebrix_hmd_tracking::sync_timeline`).
//!
//! Settings: the viewer's own values (eye separation, position tracking on or off, render
//! scale, late latch, lens correction, reprojection, recentre on put-on, controllers) can be kept in
//! `~/.config/hmd/settings.json` (see [`settings`]); command-line flags override them, and
//! `hmd-demo [flags] --save-settings` writes the values in effect to that file and exits.
//!
//! # Running it
//!
//! Before the first run: the headset plugged in (video and USB) and switched on, its profile
//! found (`--profile`, `CODEBRIX_HMD_PROFILE` or `~/.config/hmd/headset.profile.json`), the
//! udev rules of `setup/` installed, and an X11 desktop (the panel is taken from it as a
//! RandR output lease). `hmd-tool info` and `hmd-display-test` are the smaller checks to
//! pass first.
//!
//! The plain run (`hmd-demo`, 60 s): put the headset on and look straight ahead as it
//! starts. About 0.8 s after the first motion sample the view is recentred, so that the
//! heading you face becomes north: the red N wall straight ahead (W yellow to the left, E
//! green to the right, S blue behind; see [`scene`]). Then look and move around: turning
//! should show each wall in its direction, the world should stay still while the head
//! turns (no swimming or lag), and leaning should move the near table cubes against the far
//! walls. With position tracking the lamp low in view turns from pulsing blue to steady
//! green within a few seconds in a lit room; in a dark room it stays blue and only the
//! orientation is tracked. With controllers, switch each one on and align it as the text
//! printed at start-up says ([`controllers::START_TEXT`]); the five grey cubes are targets
//! for the trigger.
//!
//! What it prints: the profile and settings in use, the headset model and the outcome of
//! the screens-on command, the optics from the calibration (each eye's field of view and
//! position, the render scale that would sample 1:1 at the lens centre), the output, mode,
//! adapter and eye texture size; then once a second a status line (presents per second,
//! refreshes missed, GPU time of the scene and of the lens correction, the reprojection's
//! correction angle, yaw/pitch/roll, the motion sensor's rate, lens and eye separation, how
//! many CPUs other programs kept busy), a position line and one line per controller; lines
//! for every event (recentre, put on, IPD dial moved, tracker state changes, controller
//! found, aligned or lost); and a summary at the end.
//!
//! A good run on the Samsung HMD Odyssey: about 90 presents per second with no or very few
//! refreshes missed, GPU scene plus lens correction well inside the 11.1 ms frame, the
//! motion sensor at about 1000 samples per second (its rate, see
//! `codebrix_hmd_wmr::protocol`), and, with the headset resting on a table, a "yaw change
//! from 2 s to the end" in the summary near zero. Signs of trouble: missed refreshes
//! every second (the summary's per-thread CPU and wait figures and the "other programs kept
//! ... CPUs busy" line show whether the machine was too busy); "the cameras could not be
//! started" (rotation only); a lamp blinking red (the head tracker lost its position: the
//! shown position freezes until it recovers); the watchdog ending the process (a frame hung
//! for 3 s; the lease is freed when the process ends).

mod controller_model;
mod controllers;
mod offscreen;
mod scene;
mod settings;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use codebrix_hmd_core::glam::{EulerRot, Mat3, Quat, Vec3};
use codebrix_hmd_core::{
    Headset, HmdResult, LensSeparation, SeparationSmoother, MotionScript, OrientationPredictor, Pose,
    StereoOptics, SyntheticHeadset, TrackingConfig, TrackingService, view_matrix, yaw_pitch_roll,
};
use codebrix_hmd_display::{Capture, DisplayOptions, DistortionMethod, FrameStats, HmdDisplay, ModeRequest, Summary};
use codebrix_hmd_record::{LiveConfig, LiveHeadset, WriterOptions};
use codebrix_hmd_tracking::controller_position::{ControllerFrames, ControllerPositionConfig};
use codebrix_hmd_tracking::cpu::{CpuTimes, ThreadSched, ThreadUse, thread_use};
use codebrix_hmd_tracking::{HeadTracker, HeadTrackerConfig, PositionMode, RecordTarget, RenderPose};
use codebrix_hmd_vio::VioConfig;
use codebrix_hmd_profile::HeadsetProfile;
use codebrix_hmd_wmr::WmrHeadset;

use crate::controllers::{Controllers, WmrControllerSource};
use crate::scene::{EYE_HEIGHT, EyeView, Scene};

const USAGE: &str = "\
usage: hmd-demo [--seconds N] [--scale S] [--no-reproject] [--mode WxH@Hz] [--capture FILE]
                [--distortion mesh|pixel] [--late-latch MS] [--ipd MM|calibration]
                [--no-put-on-recentre] [--position | --no-position] [--record NAME]
                [--controllers | --no-controllers]
                [--controller-position | --no-controller-position]
                [--controller-frames room|short|both] [--controller-exposure US] [--controller-gain G]
                [--selftest DIR] [--selftest-offscreen DIR [--controller-poses FILE]]
                [--benchmark] [--save-settings]

  --seconds N         how long to run (1..=3600, default 60)
  --scale S           eye texture size relative to the panel half (0.5..=2, default 1.4)
  --no-reproject      do not reproject the eye images just before presenting
  --mode WxH@Hz       panel mode (default: the headset profile's native mode, 2880x1600@90
                      on the Samsung HMD Odyssey)
  --capture FILE      write the last presented panel image to FILE (binary PPM)
  --distortion M      lens correction: pixel (default: evaluated per pixel) or mesh
  --late-latch MS     sample the head orientation for reprojection and submit the lens
                      correction MS milliseconds before the frame's vblank (default 5.5;
                      0 = at once, right after the scene is submitted)
  --ipd MM            eye separation for the stereo views, in mm (50..=80), instead of
                      following the headset's lens separation (IPD dial)
  --ipd calibration   eye separation as in the factory calibration (66.0 mm on the
                      development headset)
  --no-put-on-recentre  do not recentre when the wear sensor says the headset was put on
  --position          track the head's position too (the default): cameras and
                      visual-inertial tracker; a lamp low in view shows the tracker's state:
                      blue initialising, green tracking, amber degraded, red blinking lost
                      (position frozen). Given explicitly, a failure to start the cameras is
                      an error; otherwise the demo then continues with rotation only
  --no-position       rotation only (the cameras are not used)
  --record NAME       record the cameras and the motion sensor to captures/NAME while running
                      (replay with hmd-tool track or hmd-tool vio), and the controllers' raw
                      reports to captures/NAME-controllers.txt (replay both with
                      hmd-tool controller-live), and with the LED sync on its loops'
                      history to captures/NAME-sync.txt
  --controllers       use the motion controllers (the default): each is drawn with a ray once
                      switched on; tap its menu button while pointing straight ahead to line
                      its heading up with yours
  --no-controllers    do not look for motion controllers
  --controller-position  track the controllers' positions by their LEDs (needs controllers
                      and position tracking; only after a controller's menu tap, which the
                      cameras then judge): drawn solid where they are, the rotation still
                      from the motion sensor
  --no-controller-position  no LED tracking (the default): controllers are drawn at a
                      stand-in place in front of you
  --controller-frames F  where to look for the LEDs: short (default: the short-exposure
                      controller frames, 60 per second, the LEDs pulsing in step with
                      them; cameras at 90 frames per second, the head tracker still
                      gets its 30 room frames per second), room (the head tracker's
                      frames, 30 per second, LEDs not synchronised) or both
  --controller-exposure US  exposure of the controller frames, microseconds (1..=9000,
                      default 400; for short and both)
  --controller-gain G  gain of the controller frames (16..=255, default 24)
  --selftest DIR      scripted head motion instead of the motion sensor (and two scripted
                      controllers); captures panel images at known orientations into DIR
                      (runs about 25 s)
  --selftest-offscreen DIR  check the controllers and the scene without the headset: no
                      headset device or display is opened; scripted controllers, both eye
                      images rendered offscreen and captured into DIR, GPU cost measured
                      (about 30 s)
  --controller-poses FILE  with --selftest-offscreen: instead of the script, draw the
                      controller poses of FILE (hmd-tool controller-live --poses), one
                      capture per line, into DIR
  --benchmark         cycle through render scales and both correction methods (60 s;
                      rotation only unless --position is given)
  --save-settings     write the values in effect (settings file plus this command line's
                      flags: --ipd, --position/--no-position, --scale, --late-latch,
                      --distortion, --no-reproject, --no-put-on-recentre,
                      --controllers/--no-controllers, --controller-position/
                      --no-controller-position, --controller-frames, --controller-exposure,
                      --controller-gain) to the settings
                      file and exit, without opening the headset

settings file: $XDG_CONFIG_HOME/hmd/settings.json, or ~/.config/hmd/settings.json; a JSON
object with any of the keys eye_separation (mm, \"lenses\" or \"calibration\"), position,
render_scale, late_latch_ms, distortion (\"pixel\" or \"mesh\"), reproject, put_on_recentre,
controllers, controller_position, controller_frames (\"room\", \"short\" or \"both\"),
controller_exposure_us, controller_gain, controller_tracking (an object with the LED
tracking's tuning values; --save-settings writes them all).
Command-line flags override it. Example: hmd-demo --ipd 58 --save-settings

captures/ above is the captures folder, decided when the demo runs: $CODEBRIX_HMD_CAPTURES
if set, else $XDG_DATA_HOME/codebrix-hmd/captures, else ~/.local/share/codebrix-hmd/captures
(created on first use). --selftest-offscreen needs, for a model whose calibration is read
from the headset, a stored calibration of one such headset there as PROFILE-ID-calibration.json
(samsung-hmd-odyssey-calibration.json for the Samsung HMD Odyssey; the source tree has one as
a test fixture, crates/codebrix-hmd-wmr/tests/fixtures/odyssey-headset-calibration.json).";

/// The default render scale (chosen). MEASURED on the development laptop's Intel UHD 770
/// at 2880x1600 @ 90 Hz with this demo's GPU timestamps (`--benchmark` prints them; the
/// figures of that run were not kept): this scene 2.9 ms plus lens correction 2.4 ms of
/// GPU time per frame, about half of the 11.1 ms frame. Longer logged runs of an
/// application on the same laptop put the per-pixel lens correction with reprojection at
/// 2.54 to 2.57 ms.
/// 1.68 would match the panel's resolution at the lens centre (`print_optics` prints the
/// value computed from the calibration).
const DEFAULT_SCALE: f32 = 1.4;
/// Late latching: the lens correction (about 2.4 to 2.6 ms of GPU time on the development
/// laptop, see `DEFAULT_SCALE`) is submitted, with the newest head orientation, this long
/// before the frame's vblank. Chosen from runs on the development laptop: at 4 ms some
/// refreshes were missed, at 5.5 ms none (those runs' figures were not kept).
const DEFAULT_LATE_LATCH: Duration = Duration::from_micros(5500);
/// Frames left out of the summary statistics (mode set, pipeline warm-up).
const WARM_UP_FRAMES: usize = 10;
/// A frame that takes longer than this ends the process.
const FRAME_HANG: Duration = Duration::from_secs(3);
/// The first frame may take this long (device creation, mode set).
const FIRST_FRAME_HANG: Duration = Duration::from_secs(30);
/// How much longer than the run the watchdog lets the process live.
const WATCHDOG_GRACE: Duration = Duration::from_secs(30);
/// Range accepted by `--ipd`, in millimetres (chosen). Wider than the dial's range (60.7 to
/// 71.6 mm at its two end stops, measured on the development headset, see
/// `codebrix_hmd_wmr::models`): a viewer's eyes need not be where the lenses can go.
pub(crate) const EYE_SEPARATION_RANGE_MM: std::ops::RangeInclusive<f32> = 50.0..=80.0;

/// Where the eye separation used for the stereo views comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum EyeSeparation {
    /// The headset's lens separation (IPD dial); the calibration's value until the dial
    /// first reports.
    FollowLenses,
    /// The factory calibration's eye separation.
    Calibration,
    /// A fixed value (metres) from `--ipd`.
    Fixed(f32),
}

impl EyeSeparation {
    /// The eye separation (metres) to aim for, given the calibration's and the newest
    /// lens separation.
    fn target(self, calibrated: f32, lens: Option<f32>) -> f32 {
        match self {
            EyeSeparation::FollowLenses => lens.unwrap_or(calibrated),
            EyeSeparation::Calibration => calibrated,
            EyeSeparation::Fixed(m) => m,
        }
    }

    fn describe(self, calibrated: f32, origin: Origin) -> String {
        let from = match origin {
            Origin::Default => String::new(),
            Origin::Settings => " (settings file)".to_string(),
            Origin::Flag => match self {
                EyeSeparation::FollowLenses => String::new(),
                EyeSeparation::Calibration => " (--ipd calibration)".to_string(),
                EyeSeparation::Fixed(_) => " (--ipd)".to_string(),
            },
        };
        match self {
            EyeSeparation::FollowLenses => format!(
                "following the lens separation (the calibration's {:.1} mm until the dial reports){from}",
                calibrated * 1000.0
            ),
            EyeSeparation::Calibration => format!("{:.1} mm, from the calibration{from}", calibrated * 1000.0),
            EyeSeparation::Fixed(m) => format!("{:.1} mm{from}", m * 1000.0),
        }
    }
}

/// Where a setting's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// The built-in default.
    Default,
    /// The settings file.
    Settings,
    /// A command-line flag.
    Flag,
}

struct Args {
    seconds: u64,
    scale: f32,
    reproject: bool,
    mode: Option<ModeRequest>,
    capture: Option<PathBuf>,
    distortion: DistortionMethod,
    late_latch: Option<Duration>,
    selftest: Option<PathBuf>,
    benchmark: bool,
    eye_separation: EyeSeparation,
    eye_separation_origin: Origin,
    recentre_on_put_on: bool,
    position: bool,
    position_origin: Origin,
    record: Option<String>,
    save_settings: bool,
    controllers: bool,
    controllers_origin: Origin,
    controller_position: bool,
    controller_position_origin: Origin,
    controller_frames: ControllerFrames,
    controller_exposure_us: u16,
    controller_gain: u8,
    /// Every LED tracking value (frames, exposure and gain folded in at the end of parsing).
    controller_tuning: ControllerPositionConfig,
    selftest_offscreen: Option<PathBuf>,
    controller_poses: Option<PathBuf>,
    /// The headset profile (`--profile FILE`, else `CODEBRIX_HMD_PROFILE`, else the user's
    /// `~/.config/hmd/headset.profile.json`); every mode that opens the headset, and the
    /// offscreen self-test (for the optics), needs one.
    profile: Option<Arc<HeadsetProfile>>,
}

impl Args {
    /// The headset profile, required.
    fn profile(&self) -> Result<Arc<HeadsetProfile>, String> {
        self.profile.clone().ok_or_else(|| codebrix_hmd_profile::locate::HOW_TO_SUPPLY.to_string())
    }

    /// Whether the controllers' positions are tracked by their LEDs (needs the controllers
    /// and the head's position).
    fn tracks_controller_positions(&self) -> bool {
        self.controllers && self.position && self.controller_position && self.selftest.is_none()
    }

    /// The camera settings: at the model's controller-frame rate (90 frames per second
    /// on the Samsung HMD Odyssey) with exposed controller frames when the controller
    /// tracking uses them, otherwise the head tracker's 30.
    fn live_config(&self, profile: &HeadsetProfile) -> HmdResult<LiveConfig> {
        if self.tracks_controller_positions() { self.controller_tuning.live_config(LiveConfig::default(), profile) } else { Ok(LiveConfig::default()) }
    }

    /// Whether the cameras are read (position tracking or recording).
    fn uses_cameras(&self) -> bool {
        self.selftest.is_none() && (self.position || self.record.is_some())
    }

    /// Whether the cameras were asked for explicitly (`--position` or `--record`), so that
    /// a failure to start them is an error rather than a fall-back to rotation only.
    fn cameras_required(&self) -> bool {
        self.position_origin == Origin::Flag && self.position || self.record.is_some()
    }

    /// The values to keep in the settings file (`--save-settings`).
    fn to_settings(&self) -> settings::Settings {
        settings::Settings {
            eye_separation: Some(self.eye_separation),
            position: Some(self.position),
            render_scale: Some(self.scale),
            late_latch_ms: Some(self.late_latch.map_or(0.0, |d| d.as_secs_f64() * 1000.0)),
            distortion: Some(self.distortion),
            reproject: Some(self.reproject),
            put_on_recentre: Some(self.recentre_on_put_on),
            controllers: Some(self.controllers),
            controller_position: Some(self.controller_position),
            controller_frames: Some(self.controller_frames),
            controller_exposure_us: Some(self.controller_exposure_us),
            controller_gain: Some(self.controller_gain),
            controller_tracking: Some(self.controller_tuning),
        }
    }
}

/// Whether position tracking is on unless `--position` / `--no-position` or the settings
/// file say otherwise.
const DEFAULT_POSITION: bool = true;

/// Whether the controllers' positions are tracked by their LEDs unless
/// `--controller-position` or the settings file say otherwise: off in the demo, which keeps
/// the rotation-only behaviour (an application can default it on through the same
/// configuration).
const DEFAULT_CONTROLLER_POSITION: bool = false;

/// Whether `name` is acceptable as a recording name (a plain directory name).
fn valid_recording_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// The captures folder (recordings stay inside it), decided at run time by
/// [`codebrix_hmd_core::captures_dir`]: `$CODEBRIX_HMD_CAPTURES`, else
/// `$XDG_DATA_HOME/codebrix-hmd/captures`, else `~/.local/share/codebrix-hmd/captures`.
use codebrix_hmd_core::captures_dir;

/// Parses the command line (without the program name) over the values of the settings
/// file (built-in defaults where it has none).
fn parse_args(command_line: impl IntoIterator<Item = String>, saved: &settings::Settings, base: ControllerPositionConfig) -> Result<Args, String> {
    // The LED tracking: the settings file's values (themselves over the headset profile's),
    // else the profile's (`base`).
    let tuning = saved.controller_tracking.unwrap_or(base);
    let mut args = Args {
        seconds: 60,
        scale: saved.render_scale.unwrap_or(DEFAULT_SCALE),
        reproject: saved.reproject.unwrap_or(true),
        mode: None,
        capture: None,
        distortion: saved.distortion.unwrap_or(DistortionMethod::PerPixel),
        late_latch: match saved.late_latch_ms {
            Some(ms) => (ms != 0.0).then(|| Duration::from_secs_f64(ms / 1000.0)),
            None => Some(DEFAULT_LATE_LATCH),
        },
        selftest: None,
        benchmark: false,
        eye_separation: saved.eye_separation.unwrap_or(EyeSeparation::FollowLenses),
        eye_separation_origin: if saved.eye_separation.is_some() { Origin::Settings } else { Origin::Default },
        recentre_on_put_on: saved.put_on_recentre.unwrap_or(true),
        position: saved.position.unwrap_or(DEFAULT_POSITION),
        position_origin: if saved.position.is_some() { Origin::Settings } else { Origin::Default },
        record: None,
        save_settings: false,
        controllers: saved.controllers.unwrap_or(true),
        controllers_origin: if saved.controllers.is_some() { Origin::Settings } else { Origin::Default },
        controller_position: saved.controller_position.unwrap_or(DEFAULT_CONTROLLER_POSITION),
        controller_position_origin: if saved.controller_position.is_some() { Origin::Settings } else { Origin::Default },
        controller_frames: saved.controller_frames.unwrap_or(tuning.frames),
        controller_exposure_us: saved.controller_exposure_us.unwrap_or(tuning.exposure_us),
        controller_gain: saved.controller_gain.unwrap_or(tuning.gain),
        controller_tuning: tuning,
        selftest_offscreen: None,
        controller_poses: None,
        profile: None,
    };
    let mut position_flag = None;
    let mut it = command_line.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--seconds" => {
                args.seconds = value("--seconds")?.parse().map_err(|_| "--seconds needs a whole number".to_string())?;
                if !(1..=3600).contains(&args.seconds) {
                    return Err("--seconds must be between 1 and 3600".into());
                }
            }
            "--scale" => {
                args.scale = value("--scale")?.parse().map_err(|_| "--scale needs a number".to_string())?;
                if !settings::valid_render_scale(args.scale) {
                    return Err("--scale must be between 0.5 and 2".into());
                }
            }
            "--no-reproject" => args.reproject = false,
            "--mode" => args.mode = Some(value("--mode")?.parse()?),
            "--capture" => args.capture = Some(value("--capture")?.into()),
            "--distortion" => {
                args.distortion = match value("--distortion")?.as_str() {
                    "mesh" => DistortionMethod::Mesh,
                    "pixel" => DistortionMethod::PerPixel,
                    other => return Err(format!("unknown distortion method '{other}'")),
                }
            }
            "--late-latch" => {
                let ms: f64 = value("--late-latch")?.parse().map_err(|_| "--late-latch needs a number".to_string())?;
                if !settings::valid_late_latch_ms(ms) {
                    return Err("--late-latch must be 0 (off) or between 0.5 and 11 ms".into());
                }
                args.late_latch = (ms != 0.0).then(|| Duration::from_secs_f64(ms / 1000.0));
            }
            "--ipd" => {
                let v = value("--ipd")?;
                args.eye_separation = if v == "calibration" {
                    EyeSeparation::Calibration
                } else {
                    let mm: f32 = v.parse().map_err(|_| "--ipd needs millimetres or 'calibration'".to_string())?;
                    if !EYE_SEPARATION_RANGE_MM.contains(&mm) {
                        return Err(format!(
                            "--ipd must be between {} and {} mm",
                            EYE_SEPARATION_RANGE_MM.start(),
                            EYE_SEPARATION_RANGE_MM.end()
                        ));
                    }
                    EyeSeparation::Fixed(mm / 1000.0)
                };
                args.eye_separation_origin = Origin::Flag;
            }
            "--no-put-on-recentre" => args.recentre_on_put_on = false,
            "--position" => position_flag = Some(true),
            "--no-position" => position_flag = Some(false),
            "--record" => {
                let name = value("--record")?;
                if !valid_recording_name(&name) {
                    return Err("--record: use letters, digits, '-', '_' and '.' only (not first)".into());
                }
                args.record = Some(name);
            }
            "--selftest" => args.selftest = Some(value("--selftest")?.into()),
            "--selftest-offscreen" => args.selftest_offscreen = Some(value("--selftest-offscreen")?.into()),
            "--controller-poses" => args.controller_poses = Some(value("--controller-poses")?.into()),
            "--controllers" | "--no-controllers" => {
                args.controllers = arg == "--controllers";
                args.controllers_origin = Origin::Flag;
            }
            "--controller-position" | "--no-controller-position" => {
                args.controller_position = arg == "--controller-position";
                args.controller_position_origin = Origin::Flag;
            }
            "--controller-frames" => {
                let v = value("--controller-frames")?;
                args.controller_frames =
                    ControllerFrames::parse(&v).ok_or_else(|| format!("--controller-frames must be room, short or both, not '{v}'"))?;
            }
            "--controller-exposure" => {
                let v = value("--controller-exposure")?;
                args.controller_exposure_us = v
                    .parse()
                    .ok()
                    .filter(|e| settings::CONTROLLER_EXPOSURE_RANGE_US.contains(e))
                    .ok_or_else(|| format!("--controller-exposure must be whole microseconds from 1 to 9000, not '{v}'"))?;
            }
            "--controller-gain" => {
                let v = value("--controller-gain")?;
                args.controller_gain = v
                    .parse()
                    .ok()
                    .filter(|g| settings::CONTROLLER_GAIN_RANGE.contains(g))
                    .ok_or_else(|| format!("--controller-gain must be a whole number from {} to 255, not '{v}'", settings::CONTROLLER_GAIN_RANGE.start()))?;
            }
            "--benchmark" => args.benchmark = true,
            "--save-settings" => args.save_settings = true,
            "-h" | "--help" => return Err(String::new()),
            other => return Err(format!("unknown argument '{other}'")),
        }
    }
    if args.selftest.is_some() && args.benchmark {
        return Err("--selftest and --benchmark cannot be combined".into());
    }
    if args.controller_poses.is_some() && args.selftest_offscreen.is_none() {
        return Err("--controller-poses draws poses offscreen: it needs --selftest-offscreen DIR".into());
    }
    if args.selftest_offscreen.is_some()
        && (args.selftest.is_some()
            || args.benchmark
            || args.record.is_some()
            || args.capture.is_some()
            || args.save_settings
            || position_flag.is_some())
    {
        return Err("--selftest-offscreen opens nothing of the headset: no other mode, --position, --record or --capture".into());
    }
    if args.selftest.is_some() && (position_flag == Some(true) || args.record.is_some()) {
        return Err("--selftest uses a scripted motion: no --position or --record".into());
    }
    if args.save_settings
        && (args.selftest.is_some() || args.benchmark || args.record.is_some() || args.capture.is_some())
    {
        return Err("--save-settings only saves settings: no --selftest, --benchmark, --record or --capture".into());
    }
    if let Some(on) = position_flag {
        args.position = on;
        args.position_origin = Origin::Flag;
    }
    args.controller_tuning = ControllerPositionConfig {
        frames: args.controller_frames,
        exposure_us: args.controller_exposure_us,
        gain: args.controller_gain,
        ..args.controller_tuning
    };
    // The self-test is always rotation only; the benchmark too unless --position asks.
    if args.selftest.is_some() || (args.benchmark && position_flag != Some(true)) {
        args.position = false;
    }
    if args.selftest.is_some() {
        args.seconds = SELFTEST_SECONDS;
    }
    if args.benchmark {
        args.seconds = (BENCHMARK_STEP.as_secs() * BENCHMARK.len() as u64).max(args.seconds.min(60));
    }
    Ok(args)
}

/// Takes `--profile FILE` out of the command line.
fn take_profile_option(line: &mut Vec<String>) -> Result<Option<PathBuf>, String> {
    let Some(i) = line.iter().position(|a| a == "--profile") else { return Ok(None) };
    if i + 1 >= line.len() {
        return Err("--profile needs a file".into());
    }
    let file = PathBuf::from(line.remove(i + 1));
    line.remove(i);
    if line.iter().any(|a| a == "--profile") {
        return Err("--profile given twice".into());
    }
    Ok(Some(file))
}

fn main() -> ExitCode {
    // Ctrl+C, SIGTERM and SIGHUP release the controllers' LED rings before the demo exits (the X
    // server frees the display lease when the process ends).
    if let Err(e) = codebrix_hmd_wmr::controller::release::install_signal_release(Duration::from_millis(700), None) {
        eprintln!("warning: Ctrl+C will not release the controllers' LEDs ({e})");
    }
    let mut command_line: Vec<String> = std::env::args().skip(1).collect();
    // The headset profile first: the settings file's LED tracking values apply over its.
    let profile = match take_profile_option(&mut command_line).and_then(|file| codebrix_hmd_profile::locate::find(file.as_deref())) {
        Ok(found) => found,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let base = match &profile {
        Some((p, located)) => {
            println!("headset profile: {} (\"{}\", {} from {})", p.name, p.id, located.path.display(), located.origin);
            match ControllerPositionConfig::for_profile(p) {
                Ok((c, warnings)) => {
                    for w in p.warnings().iter().chain(&warnings) {
                        println!("warning: {w}");
                    }
                    c
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            }
        }
        None => ControllerPositionConfig::default(),
    };
    let settings_path = settings::default_settings_path();
    let loaded = match settings_path.as_deref().map(|p| settings::Settings::load_over(p, &base)).transpose() {
        Ok(l) => l.flatten(),
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!("(fix or remove the settings file; hmd-demo --save-settings rewrites it)");
            return ExitCode::from(2);
        }
    };
    let saved = loaded.as_ref().map(|l| l.settings).unwrap_or_default();
    let args = match parse_args(command_line, &saved, base) {
        Ok(a) => Args { profile: profile.map(|(p, _)| p), ..a },
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Some(l) = &loaded {
        for warning in &l.warnings {
            println!("warning: {warning}");
        }
    }
    if args.save_settings {
        let Some(path) = settings_path else {
            eprintln!("error: no configuration directory (neither XDG_CONFIG_HOME nor HOME is an absolute path)");
            return ExitCode::FAILURE;
        };
        return match args.to_settings().save(&path) {
            Ok(text) => {
                println!("settings written to {}:\n{}", path.display(), text.trim_end());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match (&loaded, &settings_path) {
        (Some(l), _) => println!("settings: {} ({})", l.path.display(), l.settings.describe()),
        (None, Some(path)) => println!(
            "settings: none ({} does not exist; hmd-demo [flags] --save-settings writes it)",
            path.display()
        ),
        (None, None) => println!("settings: none (no configuration directory: XDG_CONFIG_HOME and HOME unset)"),
    }
    let result = match (&args.selftest_offscreen, &args.controller_poses) {
        (Some(dir), Some(poses)) => args.profile().map_err(Into::into).and_then(|p| offscreen::draw_poses(&p, dir, poses)),
        (Some(dir), None) => args.profile().map_err(Into::into).and_then(|p| offscreen::run(&p, dir)),
        _ => run(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Ends the process if the run hangs: no frame for [`FRAME_HANG`], no first frame for
/// [`FIRST_FRAME_HANG`], or the whole run going past its time plus [`WATCHDOG_GRACE`].
/// The X server frees the output lease when the process ends.
struct Watchdog {
    base: Instant,
    heartbeat_ms: Arc<AtomicU64>,
}

impl Watchdog {
    fn start(seconds: u64) -> Self {
        let base = Instant::now();
        let heartbeat_ms = Arc::new(AtomicU64::new(u64::MAX));
        let beat = Arc::clone(&heartbeat_ms);
        std::thread::spawn(move || {
            let limit = Duration::from_secs(seconds) + WATCHDOG_GRACE;
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let now = base.elapsed();
                let last = beat.load(Ordering::Relaxed);
                let reason = if now > limit {
                    Some(format!("the run did not finish within {} s", limit.as_secs()))
                } else if last == u64::MAX && now > FIRST_FRAME_HANG {
                    Some(format!("no frame within {} s of the start", FIRST_FRAME_HANG.as_secs()))
                } else if last != u64::MAX && now.saturating_sub(Duration::from_millis(last)) > FRAME_HANG {
                    Some(format!("no frame for {} s", FRAME_HANG.as_secs()))
                } else {
                    None
                };
                if let Some(reason) = reason {
                    eprintln!("watchdog: {reason}; exiting (the X server frees the lease)");
                    // The controllers' threads still run: they release their LED rings
                    // (bounded) before the process goes.
                    if codebrix_hmd_wmr::controller::release::held() > 0
                        && !codebrix_hmd_wmr::controller::release::release_all_and_wait(Duration::from_millis(700))
                    {
                        eprintln!("watchdog: not every controller's LED release finished in time");
                    }
                    std::process::exit(3);
                }
            }
        });
        Self { base, heartbeat_ms }
    }

    fn beat(&self) {
        self.heartbeat_ms.store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
    }
}

/// Starts tracking with the real motion sensor, retrying for a while if the headset is
/// busy (another process reading the motion sensor).
fn start_real_tracking(profile: &Arc<HeadsetProfile>) -> Result<TrackingService, Box<dyn std::error::Error>> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let profile = Arc::clone(profile);
        let open = move || {
            let headset = WmrHeadset::open(profile)?;
            // The motion sensor's reader must get a CPU at once when a report arrives.
            codebrix_hmd_tracking::cpu::make_current_thread_responsive();
            Ok(headset)
        };
        match TrackingService::start(open, TrackingConfig::default()) {
            Ok(service) => return Ok(service),
            Err(e) if attempt < 5 => {
                println!("opening the headset failed ({e}); retrying in 3 s");
                std::thread::sleep(Duration::from_secs(3));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// Starts the sensor pipeline (cameras and motion sensor read by one owner; the
/// visual-inertial tracker when `--position`; the recorder when `--record`), retrying for
/// a while if the headset is busy.
fn start_pipeline(args: &Args) -> Result<HeadTracker, Box<dyn std::error::Error>> {
    let record = match &args.record {
        None => None,
        Some(name) => {
            let captures = captures_dir();
            std::fs::create_dir_all(&captures)?;
            let dir = captures.canonicalize()?.join(name);
            if dir.exists() {
                return Err(format!("{} exists already; choose another --record name", dir.display()).into());
            }
            Some(RecordTarget {
                dir,
                options: WriterOptions {
                    software: format!("hmd-demo {}", env!("CARGO_PKG_VERSION")),
                    ..WriterOptions::default()
                },
            })
        }
    };
    let config = HeadTrackerConfig {
        vio: args.position.then(VioConfig::default),
        record,
        controller_position: args.tracks_controller_positions().then_some(args.controller_tuning),
        ..HeadTrackerConfig::default()
    };
    let profile = args.profile()?;
    let live = args.live_config(&profile)?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let profile = Arc::clone(&profile);
        match HeadTracker::start(move || LiveHeadset::open(profile, live), config.clone()) {
            Ok(tracker) => return Ok(tracker),
            Err(e) if attempt < 5 => {
                println!("opening the headset's sensors and cameras failed ({e}); retrying in 3 s");
                std::thread::sleep(Duration::from_secs(3));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

// ---- self-test script --------------------------------------------------------------

const SELFTEST_SECONDS: u64 = 25;

/// Key orientations of the scripted motion: (time s, yaw deg, pitch deg). Between keys
/// the motion eases in and out; yaw is positive turning left (towards the west).
const SCRIPT: [(f64, f64, f64); 14] = [
    (0.0, 0.0, 0.0),
    (2.0, 0.0, 0.0),
    (3.0, 90.0, 0.0),
    (5.0, 90.0, 0.0),
    (6.0, 180.0, 0.0),
    (8.0, 180.0, 0.0),
    (9.0, 270.0, 0.0),
    (11.0, 270.0, 0.0),
    (12.0, 360.0, 0.0),
    (14.0, 360.0, 0.0),
    (15.0, 360.0, 60.0),
    (17.0, 360.0, 60.0),
    (18.0, 360.0, 0.0),
    (25.0, 360.0, 0.0),
];

fn script_orientation(t: f64) -> Quat {
    let (yaw, pitch) = script_angles(t);
    Quat::from_euler(EulerRot::YXZ, yaw.to_radians() as f32, pitch.to_radians() as f32, 0.0)
}

fn script_angles(t: f64) -> (f64, f64) {
    for pair in SCRIPT.windows(2) {
        let ((t0, y0, p0), (t1, y1, p1)) = (pair[0], pair[1]);
        if t <= t1 {
            let f = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
            let s = f * f * (3.0 - 2.0 * f);
            return (y0 + (y1 - y0) * s, p0 + (p1 - p0) * s);
        }
    }
    let last = SCRIPT[SCRIPT.len() - 1];
    (last.1, last.2)
}

/// One capture of the self-test: when, file name, what it shows, and the extra yaw
/// (degrees) added to the orientation used for rendering and for display.
struct Probe {
    at: f64,
    name: &'static str,
    note: &'static str,
    render_yaw: f32,
    display_yaw: f32,
    reproject: bool,
}

const PROBES: [Probe; 10] = [
    Probe { at: 1.5, name: "01-yaw000-north", note: "yaw 0: the red N wall straight ahead", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 4.0, name: "02-yaw090-west", note: "yaw +90 (turned left): the yellow W wall ahead", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 7.0, name: "03-yaw180-south", note: "yaw 180: the blue S wall ahead", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 10.0, name: "04-yaw270-east", note: "yaw 270 (= -90, turned right): the green E wall ahead", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 13.0, name: "05-yaw360-north", note: "back to yaw 0 after a full turn: same as 01", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 16.0, name: "06-pitch060-up", note: "looking up 60 degrees: the magenta cross overhead", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 18.6, name: "07-after-motion", note: "after the motion, head at rest again", render_yaw: 0.0, display_yaw: 0.0, reproject: true },
    Probe { at: 20.0, name: "08-render0-display10", note: "rendered at yaw 0, reprojected to yaw +10", render_yaw: 0.0, display_yaw: 10.0, reproject: true },
    Probe { at: 21.5, name: "09-render10-display10", note: "rendered at yaw +10, shown at yaw +10 (reference for 08)", render_yaw: 10.0, display_yaw: 10.0, reproject: true },
    Probe { at: 23.0, name: "10-render0-display10-noreproject", note: "rendered at yaw 0, display at yaw +10, reprojection off (looks like 01)", render_yaw: 0.0, display_yaw: 10.0, reproject: false },
];

/// Extra yaw (degrees, stored as f32 bits) the self-test adds for rendering and display.
#[derive(Default)]
struct ExtraYaw {
    render: AtomicU32,
    display: AtomicU32,
}

impl ExtraYaw {
    fn get(cell: &AtomicU32) -> Quat {
        Quat::from_rotation_y(f32::from_bits(cell.load(Ordering::Relaxed)).to_radians())
    }
}

// ---- benchmark ---------------------------------------------------------------------

const BENCHMARK_STEP: Duration = Duration::from_secs(6);
const BENCHMARK: [(f32, DistortionMethod); 10] = [
    (0.8, DistortionMethod::Mesh),
    (1.0, DistortionMethod::Mesh),
    (1.2, DistortionMethod::Mesh),
    (1.4, DistortionMethod::Mesh),
    (1.6, DistortionMethod::Mesh),
    (0.8, DistortionMethod::PerPixel),
    (1.0, DistortionMethod::PerPixel),
    (1.2, DistortionMethod::PerPixel),
    (1.4, DistortionMethod::PerPixel),
    (1.6, DistortionMethod::PerPixel),
];

// ---- the run -------------------------------------------------------------------------

fn print_optics(optics: &StereoOptics, calibration: &codebrix_hmd_core::HeadsetCalibration) {
    for eye in &optics.eyes {
        let f = eye.fov;
        println!(
            "{:?} eye: field of view {:.1} x {:.1} deg (left {:.1}, right {:.1}, up {:.1}, down {:.1}); \
             position in head ({:+.4}, {:+.4}, {:+.4}) m",
            eye.eye,
            f.horizontal_degrees(),
            f.vertical_degrees(),
            f.angle_left.to_degrees(),
            f.angle_right.to_degrees(),
            f.angle_up.to_degrees(),
            f.angle_down.to_degrees(),
            eye.pose_in_head.position.x,
            eye.pose_in_head.position.y,
            eye.pose_in_head.position.z
        );
    }
    let density = optics.eyes[0].center_pixels_per_tangent();
    let [l, r, u, d] = optics.eyes[0].fov.tangents();
    println!(
        "both eyes: {:.1} deg horizontally; calibrated eye separation {:.1} mm; angle between the eyes' axes {:.2} deg; \
         render scale for 1:1 sampling at the lens centre {:.2} (h) / {:.2} (v)",
        optics.combined_horizontal_degrees(),
        optics.eye_separation() * 1000.0,
        optics.eye_relative_rotation_degrees(),
        density.x * (r - l) / f64::from(optics.eyes[0].viewport.width),
        density.y * (u - d) / f64::from(optics.eyes[0].viewport.height)
    );
    for display in &calibration.displays {
        println!(
            "{:?} display stated field of view: {}; stated vblank-to-photon latency: {}",
            display.eye,
            display.stated_fov.map_or("not stored (0)".to_string(), |v| format!("{:?}", v)),
            display.stated_vblank_to_photon_latency.map_or("not stored (0)".to_string(), |v| v.to_string())
        );
    }
}

fn run(args: &Args) -> Result<(), Box<dyn std::error::Error>> {
    // Nothing of the headset opens without its profile: refuse before starting anything.
    args.profile()?;
    let watchdog = Watchdog::start(args.seconds);

    // Head tracking (real motion sensor, or the scripted motion for the self-test).
    let extra = Arc::new(ExtraYaw::default());
    let max_prediction = TrackingConfig::default().max_prediction;
    let pipeline = match &args.selftest {
        None if args.uses_cameras() => match start_pipeline(args) {
            Ok(tracker) => Some(tracker),
            Err(e) if !args.cameras_required() => {
                println!(
                    "position tracking: the cameras could not be started ({e}); continuing with rotation only"
                );
                None
            }
            Err(e) => return Err(e),
        },
        _ => None,
    };
    let (tracker, model_name, screens) = match (&args.selftest, pipeline) {
        (None, Some(tracker)) => {
            let screens = tracker.set_screens_on(true);
            let name = tracker.model_name().to_string();
            (tracker, name, screens)
        }
        (None, None) => {
            let tracking = start_real_tracking(&args.profile()?)?;
            let screens = tracking.set_screens_on(true);
            let name = tracking.model_name().to_string();
            (HeadTracker::rotation_only(tracking, max_prediction), name, screens)
        }
        (Some(dir), _) => {
            std::fs::create_dir_all(dir)?;
            // The real headset provides the calibration and is asked to switch its screens
            // on; then it is closed and the scripted motion takes over.
            let mut headset = WmrHeadset::open(args.profile()?)?;
            let calibration = headset.read_calibration()?;
            let screens = headset.set_screens_on(true);
            let name = headset.model_name().to_string();
            drop(headset);
            let script: MotionScript = Box::new(script_orientation);
            let tracking =
                TrackingService::start(move || Ok(SyntheticHeadset::new(calibration, script)), TrackingConfig::default())?;
            (HeadTracker::rotation_only(tracking, max_prediction), name, screens)
        }
    };
    let script_start = Instant::now();
    match screens {
        Ok(()) => println!("headset: {model_name}; screens-on command sent"),
        // Worded so that it does not read as a fault: nothing depends on the command (as observed,
        // the 2017 Samsung HMD Odyssey declares no feature reports and its panels light on the
        // video signal alone; codebrix-hmd-runtime's live.rs sends the same command).
        Err(e) => println!("headset: {model_name}; screens-on command not accepted ({e}); not needed, the panels light on the video signal"),
    }
    let handle = tracker.handle();
    let calibration = tracker.calibration().clone();
    println!(
        "position tracking: {}{}",
        if tracker.position_enabled() {
            "on (cameras and visual-inertial tracker; lamp low in view: blue initialising, green tracking, amber degraded, red blinking lost; --no-position switches it off)"
        } else if args.selftest.is_some() {
            "off (rotation only: the self-test uses a scripted motion)"
        } else if args.position {
            "off (rotation only: the cameras could not be started)"
        } else if args.benchmark && args.position_origin != Origin::Flag {
            "off (rotation only for the benchmark; --position switches it on)"
        } else if args.position_origin == Origin::Settings {
            "off (rotation only: switched off in the settings file; --position switches it on)"
        } else {
            "off (rotation only: --no-position)"
        },
        match &args.record {
            Some(name) => format!("; recording to captures/{name}"),
            None => String::new(),
        }
    );
    let optics = StereoOptics::from_calibration(&calibration)?;
    print_optics(&optics, &calibration);
    if args.selftest.is_some() {
        println!("lens separation (IPD dial): not read in the self-test (scripted motion)");
    } else {
        println!(
            "lens separation (IPD dial): unknown until the dial or the wear sensor next changes (the headset \
             reports it only on a change and does not answer a request for it)"
        );
    }
    println!("eye separation for the stereo views: {}", args.eye_separation.describe(optics.eye_separation(), args.eye_separation_origin));

    // The unit of the stored latency is not documented; if a headset ever stores one, it is
    // read as milliseconds. The development headset stores 0 for both displays (none).
    let photon_latency = calibration
        .displays
        .iter()
        .find_map(|d| d.stated_vblank_to_photon_latency)
        .map_or(Duration::ZERO, |ms| Duration::from_secs_f64(f64::from(ms.max(0.0)) / 1000.0));
    // The output (by the profile's EDID), the mode (the profile's native one unless
    // --mode) and the panel's scan-out come from the headset profile.
    let options = codebrix_hmd_display::options_for_profile(
        &*args.profile()?,
        DisplayOptions {
            mode: args.mode.clone(),
            optics: Some(optics.clone()),
            render_scale: args.scale,
            distortion: args.distortion,
            reprojection: args.reproject,
            photon_latency,
            late_latch: args.late_latch,
            ..Default::default()
        },
    );
    let mut display = HmdDisplay::open(&options)?;
    let info = display.info().clone();
    println!("output {} (connector {}), mode {}", info.output_name, info.connector_id, info.mode);
    println!(
        "adapter: {} ({:?}); surface {:?} -> {:?}; GPU timestamps {}",
        info.adapter.name,
        info.adapter.backend,
        info.surface_format,
        info.target_format,
        if info.timestamps_enabled { "on" } else { "not available" }
    );
    println!(
        "eye textures {}x{} (render scale {:.2}); lens correction {:?}; reprojection {}; scan-out {:?}; \
         photon latency {:.1} ms; late latch {}",
        info.eye_width,
        info.eye_height,
        info.render_scale,
        info.distortion,
        if args.reproject { "on" } else { "off" },
        options.scanout,
        options.photon_latency.as_secs_f64() * 1000.0,
        args.late_latch.map_or("off".to_string(), |d| format!("{:.1} ms before vblank", d.as_secs_f64() * 1000.0))
    );
    let source_handle = handle.clone();
    let source_extra = Arc::clone(&extra);
    let source: Arc<dyn OrientationPredictor> = Arc::new(move |t: Instant| {
        source_handle.predict(t).map(|q| ExtraYaw::get(&source_extra.display) * q)
    });
    display.set_orientation_source(Some(source));

    let mut scene = Scene::new(display.device(), info.eye_format);
    // Motion controllers: the real ones, or two scripted ones in the self-test (on the
    // self-test's clock). Their manager thread starts before the render thread raises its
    // own scheduling, so it does not inherit it.
    let mut raw = None;
    let mut sync_timeline = None;
    let mut controllers = if args.controllers {
        let source: Arc<dyn codebrix_hmd_tracking::controllers::ControllerSource> = match &args.selftest {
            Some(_) => Arc::new(controllers::selftest_source(script_start, |t| script_angles(t).0)),
            None => {
                let source = match &args.record {
                    Some(name) => {
                        let path = captures_dir().join(format!("{name}-controllers.txt"));
                        let source = WmrControllerSource::recording(args.profile()?, &path)?;
                        println!("controllers: recording their raw reports to {}", path.display());
                        source
                    }
                    None => WmrControllerSource::new(args.profile()?),
                };
                // The LED sync only when switched on (it also resets the controllers' clocks).
                let source = source.with_led_sync(tracker.led_sync().filter(|s| s.enabled()));
                // With a recording, the LED sync loops' history beside it (NAME-sync.txt,
                // see codebrix_hmd_tracking::sync_timeline).
                if let (Some(name), Some(sync)) = (&args.record, tracker.led_sync().filter(|s| s.enabled())) {
                    let path = captures_dir().join(format!("{name}-sync.txt"));
                    let status = tracker.controller_position().map(|p| -> codebrix_hmd_tracking::sync_timeline::StatusLines { Box::new(move || p.status_line().lines().map(String::from).collect()) });
                    sync_timeline = Some(codebrix_hmd_tracking::sync_timeline::SyncTimelineWriter::start(&path, sync, status)?);
                    println!("LED sync: its history goes to {}", path.display());
                }
                raw = source.raw_writer();
                Arc::new(source)
            }
        };
        println!("{}", controllers::START_TEXT);
        let mut c = Controllers::start(source)?;
        c.set_raw_writer(raw);
        if let Some(optics) = tracker.controller_position() {
            c.set_position_tracking(optics);
        }
        Some(c)
    } else {
        println!(
            "controllers: off ({})",
            if args.controllers_origin == Origin::Settings {
                "settings file; --controllers switches them on"
            } else {
                "--no-controllers"
            }
        );
        None
    };
    // This thread renders and late-latches: it must get a CPU at once when it wakes, even
    // when other programs keep every CPU busy. (Done here, after the pipeline's and the
    // display's threads exist: threads inherit their creator's scheduling.)
    println!("render thread: {}", codebrix_hmd_tracking::cpu::make_current_thread_responsive().describe());
    let result = frame_loop(
        args,
        &mut display,
        &mut scene,
        &tracker,
        &mut controllers,
        &optics,
        &extra,
        script_start,
        &watchdog,
    );
    let stats = display.stats(WARM_UP_FRAMES);
    let intervals = display.present_intervals_ms().to_vec();
    let close = display.close();
    let tracking_stats = handle.stats();
    let position = PositionSummary::gather(&tracker);
    let stop = tracker.stop();
    let summary = result?;
    close?;
    print_summary(&summary, &stats, &intervals, &tracking_stats);
    position.print(&summary.cpu);
    if let Some(c) = controllers {
        c.finish();
    }
    if let Some(Err(e)) = sync_timeline.and_then(|t| t.finish()) {
        println!("  LED sync timeline: writing failed: {e}");
    }
    match stop {
        Ok(report) => {
            if let Some(e) = report.tracking_error {
                println!("tracking stopped with an error: {e}");
            }
            match report.recording {
                Some(Ok(w)) => println!(
                    "  recording: {} events, {} frame sets, {:.1} MB written; dropped by the writer: {} frame sets, {} other events",
                    w.events_written,
                    w.frames_written,
                    w.bytes_written as f64 / 1e6,
                    w.frames_dropped,
                    w.events_dropped
                ),
                Some(Err(e)) => println!("  recording failed: {e}"),
                None => {}
            }
        }
        Err(e) => println!("tracking stopped with an error: {e}"),
    }
    Ok(())
}

/// What the frame loop measured, for the summary.
struct LoopSummary {
    run_time: Duration,
    frames: u64,
    yaw_start: Option<f32>,
    yaw_end: Option<f32>,
    render_horizon: Option<Summary>,
    sample_age: Option<Summary>,
    benchmark: Vec<(f32, DistortionMethod, FrameStats, u64)>,
    cpu: Option<CpuUse>,
}

// ---- position tracking: lamp, status, summary, CPU use --------------------------------

/// CPU use per thread is measured from this long after the start (device set-up and
/// warm-up left out) to the end.
const CPU_FROM: Duration = Duration::from_secs(3);

/// Colour of the status lamp low in view for a position mode, `None` for no lamp.
/// Steady green tracking, steady amber degraded, pulsing blue initialising, blinking red
/// lost: told apart by colour and by blinking, without sharp vision.
fn lamp_colour(mode: PositionMode, elapsed: Duration) -> Option<[f32; 3]> {
    let t = elapsed.as_secs_f32();
    let scale = |c: [f32; 3], k: f32| [c[0] * k, c[1] * k, c[2] * k];
    match mode {
        PositionMode::Off => None,
        PositionMode::Initialising => Some(scale([0.15, 0.35, 1.0], 0.65 + 0.35 * (t * std::f32::consts::TAU).sin())),
        PositionMode::Tracking => Some([0.1, 0.9, 0.2]),
        PositionMode::Degraded => Some([1.0, 0.62, 0.0]),
        PositionMode::Lost => Some(if ((t * 4.0) as u32).is_multiple_of(2) { [1.0, 0.08, 0.05] } else { [0.3, 0.02, 0.01] }),
    }
}

/// The once-a-second line about position tracking.
fn position_status_line(tracker: &HeadTracker, pose: &RenderPose) -> String {
    let p = pose.fused.current * 100.0;
    let mut line = format!(
        "           position ({:+.1}, {:+.1}, {:+.1}) cm, shown {}",
        p.x,
        p.y,
        p.z,
        pose.fused.mode.name()
    );
    if let Some(out) = pose.tracker {
        line += &format!(
            "; tracker {} (sigma {:.1} mm, resets {})",
            out.status.name(),
            1e3 * out.position_sigma.max_element(),
            out.resets
        );
    }
    if let Some(w) = tracker.take_tracker_window() {
        line += &format!(
            "; {} frame sets: {:.0} points, {:.1} cross-camera ({} new), {:.1} features used, {} still; tracker {:.2} ms mean, {:.2} ms max",
            w.frames,
            w.mean_points(),
            w.mean_stereo_points(),
            w.new_stereo_matches,
            w.mean_features_used(),
            w.still_frames,
            w.mean_ms(),
            1e3 * w.max_seconds
        );
        if let (Some(e), Some(g)) = (w.exposure_us, w.gain) {
            line += &format!("; exposure {e:.0} us gain {g} brightness {:.0}", w.brightness.unwrap_or(f64::NAN));
        }
    }
    if let Some(s) = tracker.pipeline_stats() {
        line += &format!("; frame sets skipped (tracker busy) {}, lost {}", s.frames_skipped, s.camera_frames_lost);
        if let Some(w) = s.recorder {
            line += &format!("; recorder {} written, {} dropped", w.frames_written, w.frames_dropped);
        }
    }
    line
}

/// What position tracking did, gathered before the tracker stops.
struct PositionSummary {
    enabled: bool,
    fusion: codebrix_hmd_tracking::FusionStats,
    total: Option<codebrix_hmd_tracking::TrackerWindow>,
    busy_seconds: Option<f64>,
    pipeline: Option<codebrix_hmd_tracking::PipelineStats>,
    resets: Option<u32>,
}

impl PositionSummary {
    fn gather(tracker: &HeadTracker) -> Self {
        Self {
            enabled: tracker.position_enabled(),
            fusion: tracker.fusion_stats(),
            total: tracker.tracker_total(),
            busy_seconds: tracker.tracker_busy_seconds(),
            pipeline: tracker.pipeline_stats(),
            resets: tracker.tracker_output().map(|o| o.resets),
        }
    }

    fn print(&self, cpu: &Option<CpuUse>) {
        if let Some(p) = &self.pipeline {
            println!(
                "  sensors (one reader): {} motion reports, {} frame sets; report read to orientation filter: mean {} us, max {} us, {} over 1 ms",
                p.imu_reports,
                p.frame_sets,
                p.handover_mean_us.map_or("-".to_string(), |v| format!("{v:.0}")),
                p.handover_max_us.map_or("-".to_string(), |v| format!("{v:.0}")),
                p.handover_over_1ms
            );
        }
        if self.enabled {
            let f = &self.fusion;
            let total: f64 = f.seconds.iter().sum();
            let shares: Vec<String> = PositionMode::ALL
                .iter()
                .filter(|m| f.seconds[m.index()] > 0.0)
                .map(|m| format!("{} {:.1} s ({:.1} %)", m.name(), f.seconds[m.index()], 100.0 * f.seconds[m.index()] / total.max(1e-9)))
                .collect();
            println!("  position: {}", shares.join(", "));
            println!(
                "  position: {} loss(es), {} anchoring(s), {} recentre(s), tracker resets {}; largest correction fed in per frame {:.3} mm; {} correction(s) too large absorbed (largest {:.3} m); largest change of the shown position per frame {:.2} mm",
                f.losses,
                f.anchors,
                f.recentres,
                self.resets.map_or("-".to_string(), |r| r.to_string()),
                1e3 * f.max_correction_step,
                f.absorbed,
                f.largest_absorbed,
                1e3 * f.max_position_step
            );
            if let (Some(w), Some(p)) = (self.total, &self.pipeline) {
                println!(
                    "  tracker: {} frame sets ({} skipped while busy); per frame set {:.1} points, {:.1} cross-camera, {:.1} features used; {:.2} ms mean, {:.2} ms max; thread busy {:.1} s",
                    w.frames,
                    p.frames_skipped,
                    w.mean_points(),
                    w.mean_stereo_points(),
                    w.mean_features_used(),
                    w.mean_ms(),
                    1e3 * w.max_seconds,
                    self.busy_seconds.unwrap_or(0.0)
                );
            }
        }
        if let Some(cpu) = cpu {
            println!(
                "  CPU use per thread over the last {:.1} s (100 % = one core; then the time spent waiting for a CPU \
                 while runnable, per second and per turn on a CPU, and preemptions per second):",
                cpu.seconds
            );
            for t in &cpu.threads {
                if t.cpu_percent >= 0.1 {
                    println!(
                        "    {:<18} (tid {:>7}) {:6.1} %   waiting {:6.2} ms/s, {:7.1} us per turn; {:6.1} preemptions/s",
                        t.name, t.tid, t.cpu_percent, t.wait_ms_per_s, t.mean_wait_us, t.preemptions_per_s
                    );
                }
            }
            println!("    process total {:.1} %", cpu.threads.iter().map(|t| t.cpu_percent).sum::<f64>());
            if let Some((mean, max)) = cpu.others_busy {
                println!(
                    "  other programs kept {mean:.2} CPUs busy on average, {max:.2} at most in one second (of {} CPUs; \
                     when they fill every CPU, frames can be missed)",
                    cpu.cpus
                );
            }
        }
    }
}

/// CPU use per thread over a stretch of time, and how busy the other programs kept the
/// machine.
struct CpuUse {
    seconds: f64,
    threads: Vec<ThreadUse>,
    /// Mean and largest one-second value of the CPUs other programs kept busy.
    others_busy: Option<(f64, f64)>,
    cpus: u32,
}

impl CpuUse {
    fn between(start: Instant, before: &[ThreadSched], others: &[f64], cpus: u32) -> Self {
        let seconds = start.elapsed().as_secs_f64();
        let threads = thread_use(before, &ThreadSched::sample_all(), seconds);
        let others_busy = (!others.is_empty())
            .then(|| (others.iter().sum::<f64>() / others.len() as f64, others.iter().copied().fold(0.0, f64::max)));
        Self { seconds, threads, others_busy, cpus }
    }
}

/// Refreshes missed among `intervals_ms`: each interval should be one period.
fn missed_refreshes(intervals_ms: &[f64], period_ms: f64) -> u64 {
    intervals_ms.iter().map(|ms| ((ms / period_ms).round() as i64 - 1).max(0) as u64).sum()
}

#[allow(clippy::too_many_arguments)]
fn frame_loop(
    args: &Args,
    display: &mut HmdDisplay,
    scene: &mut Scene,
    tracker: &HeadTracker,
    controllers: &mut Option<Controllers>,
    optics: &StereoOptics,
    extra: &ExtraYaw,
    script_start: Instant,
    watchdog: &Watchdog,
) -> Result<LoopSummary, Box<dyn std::error::Error>> {
    let tracking = &tracker.handle();
    let duration = Duration::from_secs(args.seconds);
    let period_ms = 1000.0 / display.info().mode.refresh_hz();
    let mut mode_seen: Option<PositionMode> = None;
    let mut cpu_start: Option<(Instant, Vec<ThreadSched>)> = None;
    // CPUs kept busy by other programs, once a second (from CPU_FROM on).
    let mut others_busy: Vec<f64> = Vec::new();
    let mut last_cpu_times: Option<(Instant, CpuTimes)> = None;
    let start = Instant::now();
    let mut next_status = Duration::from_secs(1);
    let mut status_interval_index = 0usize;
    let mut status_frame = 0u64;
    let mut frames = 0u64;
    let mut recentered = args.selftest.is_some();
    let mut presses_seen = 0u64;
    let mut yaw_start = None;
    let mut probe_index = 0usize;
    let mut final_capture_requested = false;
    let mut pending_probe: Option<usize> = None;
    let mut benchmark = Vec::new();
    let mut render_horizon = Vec::new();
    let mut sample_age = Vec::new();
    let mut benchmark_step = None::<usize>;
    let mut benchmark_missed_base = 0usize;
    let calibrated_separation = optics.eye_separation();
    let mut eye_separation_smoother = SeparationSmoother::default();
    let mut last_frame = Instant::now();
    let mut lens_seen: Option<LensSeparation> = None;
    let mut worn_seen: Option<bool> = None;
    let mut put_ons_seen = 0u64;
    loop {
        let elapsed = start.elapsed();
        if elapsed >= duration {
            if args.capture.is_none() || final_capture_requested {
                break;
            }
            final_capture_requested = true;
            if !display.request_capture() {
                println!("capture: the surface does not allow reading the panel image back");
                break;
            }
        }

        // Benchmark: switch the render setup every step, recording the previous one.
        if args.benchmark {
            let step = (elapsed.as_secs_f64() / BENCHMARK_STEP.as_secs_f64()) as usize;
            if step < BENCHMARK.len() && benchmark_step != Some(step) {
                if let Some(previous) = benchmark_step {
                    let (scale, method) = BENCHMARK[previous];
                    let intervals = &display.present_intervals_ms()[benchmark_missed_base..];
                    let missed = missed_refreshes(&intervals[intervals.len().saturating_sub(360)..], period_ms);
                    benchmark.push((scale, method, display.recent_stats(360), missed));
                }
                let (scale, method) = BENCHMARK[step];
                display.set_render_setup(scale, method)?;
                benchmark_step = Some(step);
                benchmark_missed_base = display.present_intervals_ms().len();
                println!("benchmark: render scale {scale:.1}, {method:?} ({}x{} per eye)", display.info().eye_width, display.info().eye_height);
            }
        }

        // Self-test probes: set the orientation offsets a little before the capture so the
        // captured frame is a steady one, then capture.
        if args.selftest.is_some() {
            let t = script_start.elapsed().as_secs_f64();
            if let Some(probe) = PROBES.get(probe_index)
                && t >= probe.at - 0.3
                && pending_probe.is_none()
            {
                extra.render.store(probe.render_yaw.to_bits(), Ordering::Relaxed);
                extra.display.store(probe.display_yaw.to_bits(), Ordering::Relaxed);
                display.set_reprojection(probe.reproject);
                if t >= probe.at {
                    display.request_capture();
                    pending_probe = Some(probe_index);
                    probe_index += 1;
                }
            }
        }

        let frame = display.begin_frame()?;
        let sampled = Instant::now();
        // The orientation is exactly the fast path's prediction (as the reprojection's);
        // the position comes from the pose fusion (the origin with position tracking off).
        let pose = tracker.render_pose(sampled, frame.display_time());
        let predicted = pose.orientation.unwrap_or(Quat::IDENTITY);
        render_horizon.push(frame.display_time().saturating_duration_since(sampled).as_secs_f64() * 1000.0);
        if let Some(state) = tracking.latest() {
            sample_age.push(sampled.saturating_duration_since(state.sample_time).as_secs_f64() * 1000.0);
        }
        let render_orientation = ExtraYaw::get(&extra.render) * predicted;
        frame.set_render_orientation(render_orientation);
        let head = Pose::new(render_orientation, Vec3::new(0.0, EYE_HEIGHT, 0.0) + pose.position);
        scene.set_status_lamp(display.queue(), &head, lamp_colour(pose.fused.mode, elapsed));
        if let Some(c) = controllers.as_mut() {
            let boxes = c.update(frame.display_time(), &head, elapsed);
            scene.set_interaction(display.queue(), &boxes);
        }
        // Eye separation for the views: smoothed, so the dial's steps do not jolt.
        let headset_state = tracking.headset_state();
        let lens_separation = headset_state.lens_separation.and_then(|l| l.metres).map(|m| m as f32);
        let eye_separation = eye_separation_smoother.update(
            args.eye_separation.target(calibrated_separation, lens_separation),
            sampled.saturating_duration_since(last_frame),
        );
        last_frame = sampled;
        let eye_poses = optics.eye_poses_with_separation(eye_separation);
        let views = [0usize, 1].map(|i| {
            let eye = &optics.eyes[i];
            let fov = frame.eye_fov(codebrix_hmd_display::Eye::BOTH[i]).unwrap_or(eye.fov);
            let in_world = head.mul_pose(&eye_poses[i]);
            EyeView {
                view_proj: fov.projection(0.05, 400.0) * view_matrix(&in_world),
                eye_to_world: Mat3::from_quat(in_world.orientation),
                fov_tangents: fov.tangents().map(|t| t as f32),
                position: in_world.position,
            }
        });
        let commands = scene.render(display.device(), display.queue(), &frame, &views);
        display.end_frame(frame, [commands])?;
        watchdog.beat();
        frames += 1;

        if let Some(capture) = display.take_capture() {
            match pending_probe.take() {
                Some(i) => {
                    let probe = &PROBES[i];
                    let dir = args.selftest.as_deref().unwrap_or(Path::new("."));
                    let path = dir.join(format!("{}.ppm", probe.name));
                    write_ppm(&path, &capture)?;
                    let ypr = yaw_pitch_roll(render_orientation);
                    println!(
                        "selftest capture {}: {} (rendered at yaw {:+.2} pitch {:+.2} roll {:+.2} deg, display yaw offset {:+.0}, reprojection {})",
                        path.display(),
                        probe.note,
                        ypr.yaw.to_degrees(),
                        ypr.pitch.to_degrees(),
                        ypr.roll.to_degrees(),
                        probe.display_yaw - probe.render_yaw,
                        if probe.reproject { "on" } else { "off" }
                    );
                    if probe_index >= PROBES.len() {
                        extra.render.store(0f32.to_bits(), Ordering::Relaxed);
                        extra.display.store(0f32.to_bits(), Ordering::Relaxed);
                        display.set_reprojection(args.reproject);
                    }
                }
                None => {
                    if let Some(path) = &args.capture {
                        write_ppm(path, &capture)?;
                        println!("captured panel image of frame {} written to {}", capture.frame_index, path.display());
                    }
                }
            }
        }

        // Recentre once tracking has settled, and when both controllers' Windows buttons
        // are pressed together (a short press). The headset's volume buttons do nothing
        // here beyond a printed line (the demo has no sound; with the udev rules of setup/
        // installed the desktop ignores them, without them it takes them as volume keys).
        let tracking_stats = tracking.stats();
        if !recentered && elapsed >= Duration::from_millis(800) && tracking.latest().is_some() {
            recentre(tracker, controllers.as_ref());
            recentered = true;
            println!(
                "recentred: the current heading is now straight ahead (to recentre again: press both controllers' Windows buttons together, briefly)"
            );
        }
        if tracking_stats.button_presses > presses_seen {
            presses_seen = tracking_stats.button_presses;
            println!("headset volume button pressed: it does nothing in the demo (no sound); to recentre, press both controllers' Windows buttons together, briefly");
        }
        if controllers.as_mut().is_some_and(|c| c.take_recentre_request()) {
            recentre(tracker, controllers.as_ref());
            println!("[{:6.1} s] both Windows buttons pressed: recentred", elapsed.as_secs_f64());
        }

        // Lens separation and wear sensor: a line on every change; recentre when the
        // headset is put on (after being off the head for a while).
        if headset_state.lens_separation != lens_seen {
            lens_seen = headset_state.lens_separation;
            if let Some(lens) = lens_seen {
                println!("{}", lens_separation_line(lens, args.eye_separation, calibrated_separation));
            }
        }
        if headset_state.worn.is_some() && headset_state.worn != worn_seen {
            worn_seen = headset_state.worn;
            println!("wear sensor: {}", if worn_seen == Some(true) { "worn" } else { "not worn" });
        }
        if headset_state.put_on_count > put_ons_seen {
            put_ons_seen = headset_state.put_on_count;
            if args.recentre_on_put_on {
                recentre(tracker, controllers.as_ref());
                println!("headset put on: recentred");
            }
        }

        // Position tracking: a line on every change of the tracker's state and of what the
        // shown position does.
        if tracker.position_enabled() {
            for (_, status) in tracker.take_status_changes() {
                println!("[{:6.1} s] tracker: {}", elapsed.as_secs_f64(), status.name());
            }
            if mode_seen != Some(pose.fused.mode) {
                mode_seen = Some(pose.fused.mode);
                // How old the tracker's newest output was (on the fast path's clock).
                let age = match (pose.tracker, tracking.latest()) {
                    (Some(out), Some(state)) => {
                        let at = HeadTracker::host_time_of(&state, out.timestamp_ns);
                        format!("{:.1} ms", 1e3 * sampled.saturating_duration_since(at).as_secs_f64())
                    }
                    _ => "-".to_string(),
                };
                println!(
                    "[{:6.1} s] shown position: {} (tracker {}, its output {} old)",
                    elapsed.as_secs_f64(),
                    match pose.fused.mode {
                        PositionMode::Off => "off",
                        PositionMode::Initialising => "held (tracker initialising)",
                        PositionMode::Tracking => "following the tracker",
                        PositionMode::Degraded => "following the tracker (degraded: coasting on the motion sensor)",
                        PositionMode::Lost => "frozen (tracker lost; rotation only until it recovers)",
                    },
                    pose.tracker.map_or("-", |o| o.status.name()),
                    age
                );
            }
        }
        if cpu_start.is_none() && elapsed >= CPU_FROM {
            cpu_start = Some((Instant::now(), ThreadSched::sample_all()));
        }

        if elapsed >= next_status {
            next_status += Duration::from_secs(1);
            let intervals = &display.present_intervals_ms()[status_interval_index..];
            status_interval_index = display.present_intervals_ms().len();
            let recent = display.recent_stats((frames - status_frame) as usize);
            status_frame = frames;
            let fps = if intervals.is_empty() { 0.0 } else { 1000.0 * intervals.len() as f64 / intervals.iter().sum::<f64>() };
            let latest = tracking.latest();
            let ypr = latest.map(|s| s.yaw_pitch_roll());
            if args.selftest.is_none() && recentered && yaw_start.is_none() && elapsed >= Duration::from_secs(2) {
                yaw_start = ypr.map(|y| y.yaw);
            }
            let mean = |s: Option<Summary>| s.map_or("-".to_string(), |s| format!("{:.2}", s.mean_ms));
            // How busy other programs kept the CPUs over the last second.
            let now_times = CpuTimes::sample().map(|t| (Instant::now(), t));
            let others = match (&last_cpu_times, &now_times) {
                (Some((a_at, a)), Some((b_at, b))) => Some(b.others_busy_since(a, (*b_at - *a_at).as_secs_f64())),
                _ => None,
            };
            last_cpu_times = now_times;
            if let Some(o) = others
                && cpu_start.is_some()
            {
                others_busy.push(o);
            }
            println!(
                "[{:6.1} s] {:6.2} fps, missed {}, GPU scene {} ms, composite {} ms, warp {} deg, \
                 yaw {} pitch {} roll {} deg, sensor {:.0} Hz, lens separation {}, eye separation {:.2} mm ({}){}",
                elapsed.as_secs_f64(),
                fps,
                missed_refreshes(intervals, period_ms),
                mean(recent.gpu_app),
                mean(recent.gpu_composite),
                recent.reprojection_degrees.map_or("-".to_string(), |s| format!("{:.2}", s.mean_ms)),
                ypr.map_or("-".to_string(), |y| format!("{:+.2}", y.yaw.to_degrees())),
                ypr.map_or("-".to_string(), |y| format!("{:+.2}", y.pitch.to_degrees())),
                ypr.map_or("-".to_string(), |y| format!("{:+.2}", y.roll.to_degrees())),
                tracking_stats.sample_rate_hz,
                lens_separation.map_or("unknown".to_string(), |m| format!("{:.2} mm", m * 1000.0)),
                eye_separation * 1000.0,
                match (args.eye_separation, lens_separation) {
                    (EyeSeparation::FollowLenses, Some(_)) => "following the dial",
                    (EyeSeparation::FollowLenses, None) => "calibration until the dial reports",
                    (EyeSeparation::Calibration, _) => "calibration",
                    (EyeSeparation::Fixed(_), _) if args.eye_separation_origin == Origin::Settings => "settings file",
                    (EyeSeparation::Fixed(_), _) => "--ipd",
                },
                others.map_or(String::new(), |o| format!(", other programs {o:.1} CPUs busy"))
            );
            if tracker.position_enabled() {
                println!("{}", position_status_line(tracker, &pose));
            } else if let Some(p) = tracker.pipeline_stats() {
                println!(
                    "           sensors: {} reports, {} frame sets; recorder {}",
                    p.imu_reports,
                    p.frame_sets,
                    p.recorder.map_or("-".to_string(), |w| format!(
                        "{} frame sets written, {} dropped, queue high water {}",
                        w.frames_written, w.frames_dropped, w.queue_high_water
                    ))
                );
            }
            if let Some(error) = &tracking_stats.error {
                println!("tracking error: {error}");
            }
            if let Some(c) = controllers.as_ref() {
                for line in c.status_lines() {
                    println!("{line}");
                }
            }
        }
    }
    if let Some(previous) = benchmark_step {
        let (scale, method) = BENCHMARK[previous];
        let intervals = &display.present_intervals_ms()[benchmark_missed_base..];
        let missed = missed_refreshes(&intervals[intervals.len().saturating_sub(360)..], period_ms);
        benchmark.push((scale, method, display.recent_stats(360), missed));
    }
    Ok(LoopSummary {
        run_time: start.elapsed(),
        frames,
        yaw_start,
        yaw_end: tracking.latest().map(|s| s.yaw_pitch_roll().yaw),
        render_horizon: Summary::of(render_horizon.get(WARM_UP_FRAMES.min(render_horizon.len())..).unwrap_or(&[])),
        sample_age: Summary::of(sample_age.get(WARM_UP_FRAMES.min(sample_age.len())..).unwrap_or(&[])),
        benchmark,
        cpu: cpu_start.map(|(at, before)| {
            CpuUse::between(at, &before, &others_busy, CpuTimes::sample().map_or(0, |t| t.cpus))
        }),
    })
}

/// Recentres the head and turns the controllers by the same change of heading, so that
/// they stay aligned with it.
fn recentre(tracker: &HeadTracker, controllers: Option<&Controllers>) {
    let handle = tracker.handle();
    let now = Instant::now();
    let before = handle.predict(now);
    tracker.recenter();
    if let (Some(c), Some(before), Some(after)) = (controllers, before, handle.predict(now)) {
        c.turn_world(controllers::recentre_turn(before, after));
    }
}

/// The line printed when the lens separation changes, with a note when the eye separation
/// used for the views is set to something else.
fn lens_separation_line(lens: LensSeparation, eye: EyeSeparation, calibrated: f32) -> String {
    let Some(metres) = lens.metres.map(|m| m as f32) else {
        return format!("lens separation (IPD dial): raw {} (no conversion known for this headset)", lens.raw);
    };
    let mut line = format!("lens separation (IPD dial): {:.2} mm (raw {})", metres * 1000.0, lens.raw);
    let target = eye.target(calibrated, Some(metres));
    if (target - metres).abs() >= 0.000_05 {
        line += &format!(
            "; note: the eye separation for the views is {:.2} mm, {:+.2} mm from the lens separation",
            target * 1000.0,
            (target - metres) * 1000.0
        );
    }
    line
}

fn summary_line(name: &str, s: Option<Summary>) {
    match s {
        Some(s) => println!(
            "  {name}: mean {:.3}, p99 {:.3}, max {:.3} (n = {})",
            s.mean_ms, s.p99_ms, s.max_ms, s.count
        ),
        None => println!("  {name}: no samples"),
    }
}

fn print_summary(summary: &LoopSummary, stats: &FrameStats, intervals: &[f64], tracking: &codebrix_hmd_core::TrackingStats) {
    let measured = intervals.get(WARM_UP_FRAMES.min(intervals.len())..).unwrap_or(&[]);
    let total_ms: f64 = measured.iter().sum();
    println!("summary:");
    println!(
        "  {} frames in {:.2} s; after {WARM_UP_FRAMES} warm-up frames {:.3} presents/s, {} refresh(es) missed, \
         {} late interval(s) (> 1.5 periods)",
        summary.frames,
        summary.run_time.as_secs_f64(),
        if total_ms > 0.0 { 1000.0 * measured.len() as f64 / total_ms } else { 0.0 },
        missed_refreshes(measured, stats.nominal_period_ms),
        stats.late_intervals
    );
    summary_line("present interval ms", stats.present_interval);
    summary_line("begin_frame wait ms", stats.acquire_wait);
    summary_line("GPU scene (both eyes) ms", stats.gpu_app);
    summary_line("GPU lens correction ms", stats.gpu_composite);
    if let Some(s) = stats.reprojection_degrees {
        println!("  reprojection angle deg: mean {:.3}, p99 {:.3}, max {:.3} (n = {})", s.mean_ms, s.p99_ms, s.max_ms, s.count);
    }
    println!("  frames reprojected for a later vblank than planned: {}", stats.retargeted_frames);
    summary_line("render pose prediction (sample to middle row lit) ms", summary.render_horizon);
    summary_line("reprojection pose prediction (sample to middle row lit) ms", stats.composite_prediction);
    summary_line("age of the newest motion sample when a frame starts ms", summary.sample_age);
    println!(
        "  tracking: {} samples, {:.0} samples/s in the last second, clock offset {}",
        tracking.samples,
        tracking.sample_rate_hz,
        tracking.clock_offset_ns.map_or("-".to_string(), |ns| format!("{ns} ns"))
    );
    if let (Some(a), Some(b)) = (summary.yaw_start, summary.yaw_end) {
        println!("  yaw change from 2 s to the end: {:+.3} deg", (b - a).to_degrees());
    }
    if !summary.benchmark.is_empty() {
        println!("  benchmark (last 360 frames of each step):");
        println!("    scale  method     eye size    scene ms (mean/p99)  correction ms (mean/p99)  missed");
        for (scale, method, s, missed) in &summary.benchmark {
            // The eye size column assumes the Samsung HMD Odyssey's panel half, 1440 x 1600
            // (the actual size of each step is printed when the step starts).
            let pair = |x: Option<Summary>| x.map_or("-".to_string(), |x| format!("{:.2} / {:.2}", x.mean_ms, x.p99_ms));
            println!(
                "    {:.1}    {:<9}  {:>4}x{:<4}   {:>18}  {:>24}  {}",
                scale,
                format!("{method:?}"),
                (1440.0 * scale).round(),
                (1600.0 * scale).round(),
                pair(s.gpu_app),
                pair(s.gpu_composite),
                missed
            );
        }
    }
}

/// Writes a capture as binary PPM (RGB), converting from the surface's byte order.
fn write_ppm(path: &Path, capture: &Capture) -> std::io::Result<()> {
    use codebrix_hmd_display::wgpu::TextureFormat as F;
    let bgra = matches!(capture.format, F::Bgra8Unorm | F::Bgra8UnormSrgb);
    let mut out = format!("P6\n{} {}\n255\n", capture.width, capture.height).into_bytes();
    out.reserve(capture.pixels.len() / 4 * 3);
    for px in capture.pixels.as_chunks::<4>().0 {
        if bgra {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        } else {
            out.extend_from_slice(&px[..3]);
        }
    }
    std::fs::write(path, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebrix_hmd_wmr::camera::{FrameRate, FrameSettings};

    #[test]
    fn script_holds_at_the_key_orientations() {
        for probe in PROBES.iter().take(6) {
            let (yaw, pitch) = script_angles(probe.at);
            assert!(yaw.rem_euclid(90.0).abs() < 1e-9 && (pitch == 0.0 || pitch == 60.0), "{yaw} {pitch}");
        }
        assert_eq!(script_angles(4.0), (90.0, 0.0));
        assert_eq!(script_angles(16.0), (360.0, 60.0));
        let q = script_orientation(4.0);
        // Yaw +90: the head's forward axis (-Z) points west (-X).
        assert!((q * Vec3::NEG_Z - Vec3::NEG_X).length() < 1e-5);
    }

    #[test]
    fn eye_separation_follows_the_dial_unless_set() {
        let calibrated = 0.066;
        assert_eq!(EyeSeparation::FollowLenses.target(calibrated, None), 0.066);
        assert_eq!(EyeSeparation::FollowLenses.target(calibrated, Some(0.0607)), 0.0607);
        assert_eq!(EyeSeparation::Calibration.target(calibrated, Some(0.0607)), 0.066);
        assert_eq!(EyeSeparation::Fixed(0.058).target(calibrated, Some(0.0607)), 0.058);
        let lens = LensSeparation { raw: 181, metres: Some(0.060739), received: Instant::now() };
        let followed = lens_separation_line(lens, EyeSeparation::FollowLenses, calibrated);
        assert_eq!(followed, "lens separation (IPD dial): 60.74 mm (raw 181)");
        let fixed = lens_separation_line(lens, EyeSeparation::Fixed(0.058), calibrated);
        assert!(fixed.ends_with("eye separation for the views is 58.00 mm, -2.74 mm from the lens separation"), "{fixed}");
    }

    /// Parses as for the Samsung HMD Odyssey (its profile's LED tracking settings).
    fn parse(line: &[&str], saved: &settings::Settings) -> Result<Args, String> {
        let base = ControllerPositionConfig::for_profile(&codebrix_hmd_profile::testing::odyssey()).unwrap().0;
        parse_args(line.iter().map(|s| s.to_string()), saved, base)
    }

    #[test]
    fn position_is_on_by_default_and_flags_switch_it() {
        let none = settings::Settings::default();
        let a = parse(&[], &none).unwrap();
        assert!(a.position && a.uses_cameras() && !a.cameras_required());
        assert_eq!(a.position_origin, Origin::Default);
        let a = parse(&["--no-position"], &none).unwrap();
        assert!(!a.position && !a.uses_cameras());
        let a = parse(&["--position"], &none).unwrap();
        assert!(a.position && a.cameras_required());
        assert!(parse(&["--record", "x"], &none).unwrap().cameras_required());
        // The self-test is rotation only without complaint; an explicit --position conflicts.
        let a = parse(&["--selftest", "/tmp/x"], &none).unwrap();
        assert!(!a.position && !a.uses_cameras());
        assert!(parse(&["--selftest", "/tmp/x", "--position"], &none).is_err());
        // The benchmark stays rotation only unless asked.
        assert!(!parse(&["--benchmark"], &none).unwrap().position);
        assert!(parse(&["--benchmark", "--position"], &none).unwrap().position);
    }

    #[test]
    fn settings_file_values_are_used_and_flags_override_them() {
        let saved = settings::Settings {
            eye_separation: Some(EyeSeparation::Fixed(0.058)),
            position: Some(false),
            render_scale: Some(1.2),
            late_latch_ms: Some(0.0),
            distortion: Some(DistortionMethod::Mesh),
            reproject: Some(false),
            put_on_recentre: Some(false),
            controllers: Some(false),
            controller_position: Some(false),
            controller_frames: Some(ControllerFrames::Short),
            controller_exposure_us: Some(250),
            controller_gain: Some(128),
            controller_tracking: None,
        };
        // Defaults when there is no file.
        let none = parse(&[], &settings::Settings::default()).unwrap();
        assert!(!none.controller_position && none.controller_frames == ControllerFrames::Short);
        assert_eq!((none.controller_exposure_us, none.controller_gain), (400, 24));
        let odyssey = codebrix_hmd_profile::testing::odyssey();
        assert_eq!(none.live_config(&odyssey).unwrap().frame_rate, FrameRate::Hz30);
        let short = parse(
            &["--controller-position", "--controller-frames", "short", "--controller-exposure", "220", "--controller-gain", "200"],
            &settings::Settings::default(),
        )
        .unwrap();
        let live = short.live_config(&odyssey).unwrap();
        assert_eq!((live.frame_rate, live.controller_frames), (FrameRate::Hz90, true));
        assert_eq!(live.controller_frame_settings, Some(FrameSettings { exposure_us: 220, gain: 200 }));
        // Without LED tracking the head tracker's camera settings stay as they are.
        let off = parse(&["--controller-frames", "short"], &settings::Settings::default()).unwrap();
        assert_eq!(off.live_config(&odyssey).unwrap().frame_rate, FrameRate::Hz30);
        assert!(parse(&["--controller-frames", "long"], &settings::Settings::default()).is_err());
        assert!(parse(&["--controller-exposure", "0"], &settings::Settings::default()).is_err());
        assert!(parse(&["--controller-gain", "256"], &settings::Settings::default()).is_err());
        assert!(parse(&["--controller-gain", "15"], &settings::Settings::default()).is_err());
        let f = parse(&[], &saved).unwrap();
        assert!(!f.controller_position && f.controller_frames == ControllerFrames::Short && f.controller_gain == 128);
        let d = parse(&[], &settings::Settings::default()).unwrap();
        assert_eq!(d.eye_separation, EyeSeparation::FollowLenses);
        assert_eq!(d.eye_separation_origin, Origin::Default);
        assert_eq!((d.scale, d.late_latch, d.distortion), (DEFAULT_SCALE, Some(DEFAULT_LATE_LATCH), DistortionMethod::PerPixel));
        // The file over the defaults.
        let f = parse(&[], &saved).unwrap();
        assert_eq!(f.eye_separation, EyeSeparation::Fixed(0.058));
        assert_eq!(f.eye_separation_origin, Origin::Settings);
        assert!(!f.position && f.position_origin == Origin::Settings);
        assert_eq!((f.scale, f.late_latch, f.distortion), (1.2, None, DistortionMethod::Mesh));
        assert!(!f.reproject && !f.recentre_on_put_on);
        assert!(f.eye_separation.describe(0.066, f.eye_separation_origin).ends_with("(settings file)"));
        // Flags over the file.
        let c = parse(&["--ipd", "61", "--position", "--scale", "1.6", "--late-latch", "4", "--distortion", "pixel"], &saved)
            .unwrap();
        assert_eq!(c.eye_separation, EyeSeparation::Fixed(0.061));
        assert_eq!(c.eye_separation_origin, Origin::Flag);
        assert!(c.position && c.position_origin == Origin::Flag);
        assert_eq!((c.scale, c.late_latch, c.distortion), (1.6, Some(Duration::from_millis(4)), DistortionMethod::PerPixel));
        // --save-settings keeps the merged values.
        let s = parse(&["--ipd", "61", "--save-settings"], &saved).unwrap();
        assert!(s.save_settings);
        let to_save = s.to_settings();
        assert_eq!(to_save.eye_separation, Some(EyeSeparation::Fixed(0.061)));
        assert_eq!(to_save.render_scale, Some(1.2));
        assert_eq!(to_save.late_latch_ms, Some(0.0));
        assert_eq!(to_save.position, Some(false));
        assert!(parse(&["--save-settings", "--record", "x"], &saved).is_err());
        assert!(parse(&["--save-settings", "--benchmark"], &saved).is_err());
        assert!(parse(&["--save-settings", "--capture", "f.ppm"], &saved).is_err());
    }

    #[test]
    fn controllers_are_on_by_default_and_switchable() {
        let none = settings::Settings::default();
        let a = parse(&[], &none).unwrap();
        assert!(a.controllers && a.controllers_origin == Origin::Default);
        assert_eq!(a.to_settings().controllers, Some(true));
        let off = parse(&["--no-controllers"], &none).unwrap();
        assert!(!off.controllers && off.controllers_origin == Origin::Flag);
        let saved = settings::Settings { controllers: Some(false), ..Default::default() };
        let f = parse(&[], &saved).unwrap();
        assert!(!f.controllers && f.controllers_origin == Origin::Settings);
        assert!(parse(&["--controllers"], &saved).unwrap().controllers);
        // The offscreen self-test runs alone.
        let o = parse(&["--selftest-offscreen", "/tmp/x"], &none).unwrap();
        assert_eq!(o.selftest_offscreen.as_deref(), Some(Path::new("/tmp/x")));
        for other in [&["--selftest", "/tmp/y"][..], &["--benchmark"], &["--position"], &["--record", "r"], &["--save-settings"]] {
            let mut line = vec!["--selftest-offscreen", "/tmp/x"];
            line.extend_from_slice(other);
            assert!(parse(&line, &none).is_err(), "{other:?}");
        }
    }

    #[test]
    fn missed_refreshes_count_whole_periods() {
        assert_eq!(missed_refreshes(&[11.1, 11.2, 22.2, 33.3, 10.9], 11.11), 3);
    }
}
