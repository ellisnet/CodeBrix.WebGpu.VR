//! The runtime's standard command-line flags, parsed over the values of the shared
//! settings file. A flag `hmd-demo` also has keeps its name and meaning there; the runtime
//! adds the dynamic render scale, the activation switches and the lean recording options
//! (and says `--controller-positions` where `hmd-demo` says `--controller-position`).
//!
//! An application parses its own command line and hands every flag it does not know to
//! [`RuntimeArgs::try_flag`]; see [`RUNTIME_USAGE`] for the flags.

use std::path::PathBuf;
use std::time::Duration;

use codebrix_hmd_display::{DistortionMethod, ModeRequest};

use crate::scale::{DEFAULT_DYNAMIC, DynamicScale, RenderScale};
use crate::settings::{self, EYE_SEPARATION_RANGE_MM, EyeSeparation, Settings};

/// The default render scale (eye texture size relative to the panel half), the same as
/// `hmd-demo`'s. CHOSEN below the scale that would match the panel's resolution at the lens
/// centre (about 1.7 on the Odyssey, from its calibration: see
/// `codebrix_hmd_display::DisplayOptions::render_scale`), to save GPU time: at 1.4 the
/// demo's scene and the lens correction together took about half of the 11.1 ms frame on
/// the development laptop's integrated GPU (OBSERVED; see `hmd-demo`'s `DEFAULT_SCALE`).
/// Another headset's lenses and panel give another matching scale.
pub const DEFAULT_SCALE: f32 = 1.4;
/// Late latching: the lens correction is submitted, with the newest head orientation, this
/// long before the frame's vblank (the same as `hmd-demo`'s). CHOSEN from runs on the
/// development laptop at 90 Hz, where the lens correction takes about 2.4 to 2.6 ms of GPU
/// time: at 4 ms some refreshes were missed, at 5.5 ms none (OBSERVED; the runs' figures
/// were not kept). A slower GPU needs a larger margin; 0 switches late latching off.
pub const DEFAULT_LATE_LATCH: Duration = Duration::from_micros(5500);
/// The longest run `--seconds` accepts.
pub const MAX_SECONDS: u64 = 4 * 3600;

/// Help text for the runtime's flags, for an application's usage message.
pub const RUNTIME_USAGE: &str = "\
runtime flags (most as in hmd-demo; the settings file ~/.config/hmd/settings.json gives defaults):
  --profile FILE      the headset profile (else CODEBRIX_HMD_PROFILE, else
                      ~/.config/hmd/headset.profile.json); an application may supply one itself
  --seconds N         end after N seconds (default: no time limit; the watchdog stays on)
  --scale S|auto      eye image size relative to the panel half: fixed (0.5..=2), or auto:
                      dynamic, following the GPU time (default: the settings file's
                      render_scale, else a fixed 1.4; an application may default to auto)
  --scale-range MIN:MAX  the dynamic scale's range (default 0.7:1.4); implies --scale auto
  --gpu-target MS     the GPU time of the eye rendering the dynamic scale holds (default 4.6)
  --no-reproject      do not reproject the eye images just before presenting
  --mode WxH@Hz       panel mode (default: the profile's native mode)
  --distortion M      lens correction: pixel (default) or mesh
  --late-latch MS     submit the lens correction MS ms before vblank (default 5.5; 0 = off)
  --ipd MM|calibration  eye separation for the stereo views (50..=80 mm)
  --no-put-on-recentre  do not recentre when the headset is put on
  --position | --no-position  head position tracking with the cameras (default on)
  --no-controllers    do not look for the motion controllers
  --controller-positions | --no-controller-positions  track the controllers' positions by
                      their LEDs (off unless the application turns it on); with them on,
                      a menu tap aligns a controller only when the cameras see it held
                      where it is shown
  --tap-heading-from-cameras | --no-tap-heading-from-cameras  at such an accepted tap,
                      take the controller's heading from the cameras (default) or assume
                      it points where you look
  --hold-to-straighten | --no-hold-to-straighten  hold an active controller still for a
                      second where its parked picture was shown: its heading is set from
                      the cameras (default on)
  --straighten-on-return | --no-straighten-on-return  an active controller back in view
                      after 15 s or more missing and more than 10 degrees off gets its
                      heading from the cameras (default on)
  --record NAME       record the session to captures/NAME (cameras, motion sensor, menu
                      taps), NAME-controllers.txt, NAME-*-calibration.json and NAME-sync.txt,
                      for hmd-tool led-eval (off by default). Lean by default: all
                      controller frames, one room frame set in 6, the head tracker's
                      poses as notes, camera frames for the first 10 minutes (about
                      0.5 GB a minute; all of them: about 1 GB a minute)
  --record-room-frames all|none|N  with --record: room frame sets kept (default 6: one in
                      6; all is needed to re-run the head tracker offline)
  --record-minutes M|none  with --record: camera frames for the first M minutes only
                      (default 10; motion sensor, notes and controller reports go on)
  --offscreen DIR     run without the headset (nothing of it is opened): scripted head and
                      controllers, eye images rendered offscreen, PNG frames saved into DIR

captures/ above is the captures folder, decided when the program runs: $CODEBRIX_HMD_CAPTURES
if set, else $XDG_DATA_HOME/codebrix-hmd/captures, else ~/.local/share/codebrix-hmd/captures,
else codebrix-hmd/captures in the system's temporary folder (created on first use). Session
logs (PROGRAM-YYYYMMDD-HHMMSS.txt) go there too.";

/// Where a setting's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The built-in default.
    Default,
    /// The settings file.
    Settings,
    /// A command-line flag.
    Flag,
}

/// The runtime's options for one run.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeArgs {
    /// End after this long; `None`: no time limit (the watchdog still ends a hung frame).
    pub seconds: Option<u64>,
    /// Eye image size relative to the panel half: fixed or dynamic.
    pub scale: RenderScale,
    /// Reproject the eye images just before presenting.
    pub reproject: bool,
    /// Panel mode.
    pub mode: Option<ModeRequest>,
    /// Lens correction.
    pub distortion: DistortionMethod,
    /// Late-latch margin (`None`: off).
    pub late_latch: Option<Duration>,
    /// Eye separation for the stereo views.
    pub eye_separation: EyeSeparation,
    /// Where [`eye_separation`](Self::eye_separation) came from.
    pub eye_separation_origin: Origin,
    /// Recentre when the wear sensor says the headset was put on.
    pub recentre_on_put_on: bool,
    /// Track the head's position with the cameras.
    pub position: bool,
    /// Where [`position`](Self::position) came from.
    pub position_origin: Origin,
    /// Use the motion controllers.
    pub controllers: bool,
    /// Track the controllers' positions by their LEDs (an application chooses the default;
    /// see [`crate::live`]).
    pub controller_positions: bool,
    /// At an accepted menu tap (camera position tracking on), take the controller's
    /// heading from the camera measurement that judged the tap (default on; see
    /// `codebrix_hmd_tracking::controller_position::TapConfig::heading_from_cameras`).
    pub tap_heading_from_cameras: bool,
    /// HOLD TO STRAIGHTEN: an active controller held still at its alignment place for a
    /// second gets its heading from the cameras (default on; see
    /// `codebrix_hmd_tracking::controllers::Straightener`).
    pub hold_to_straighten: bool,
    /// STRAIGHTEN ON RETURN: an active controller back in view after 15 s or more missing
    /// gets its heading from the cameras when it is more than 10 degrees off (default on;
    /// see `codebrix_hmd_tracking::controllers::ReturnStraightener`).
    pub straighten_on_return: bool,
    /// `--record`: keep one room-tracking frame set in this many (1: all, 0: none; the
    /// default 6, 5 a second of the 30). The head tracker's poses are recorded as notes, so
    /// offline LED analysis (`hmd-tool led-eval`) needs no more. The sizes in the usage text
    /// are worked out from the stream of a full recording of a play session of about 10 minutes
    /// (OBSERVED), measured per minute: room frame sets 588 MB, controller frame sets
    /// 417 MB, motion sensor 15 MB; so about 1 GB a minute with every room frame set and
    /// about 0.53 GB with one in 6. The defaults (one in 6, 10 minutes) are chosen to keep
    /// a session's camera frames at most about 5.3 GB.
    pub record_room_every: u32,
    /// `--record`: camera frames only for the first this many minutes (`None`: no limit;
    /// the default 10, see [`record_room_every`](Self::record_room_every)).
    pub record_minutes: Option<f64>,
    /// Record the session for offline replay under this name in the captures folder (see
    /// [`crate::record`]; off by default).
    pub record: Option<String>,
    /// Run offscreen into this directory instead of on the headset.
    pub offscreen: Option<PathBuf>,
    /// `--profile FILE`: the headset profile file given on the command line (the
    /// application decides where else to look: `codebrix_hmd_profile::locate`).
    pub profile: Option<PathBuf>,
    /// Keep a session log (a copy of everything printed, `crate::session_log`) while
    /// running on the headset: on for programs; a library embedding the runtime turns it
    /// off, because the log replaces the process's standard output and error while it runs.
    pub session_log: bool,
}

impl RuntimeArgs {
    /// The values of the settings file (built-in defaults where it has none).
    pub fn from_settings(saved: &Settings) -> Self {
        Self {
            seconds: None,
            scale: RenderScale::Fixed(saved.render_scale.unwrap_or(DEFAULT_SCALE)),
            reproject: saved.reproject.unwrap_or(true),
            mode: None,
            distortion: saved.distortion.unwrap_or(DistortionMethod::PerPixel),
            late_latch: match saved.late_latch_ms {
                Some(ms) => (ms != 0.0).then(|| Duration::from_secs_f64(ms / 1000.0)),
                None => Some(DEFAULT_LATE_LATCH),
            },
            eye_separation: saved.eye_separation.unwrap_or(EyeSeparation::FollowLenses),
            eye_separation_origin: if saved.eye_separation.is_some() { Origin::Settings } else { Origin::Default },
            recentre_on_put_on: saved.put_on_recentre.unwrap_or(true),
            position: saved.position.unwrap_or(true),
            position_origin: if saved.position.is_some() { Origin::Settings } else { Origin::Default },
            controllers: saved.controllers.unwrap_or(true),
            controller_positions: false,
            tap_heading_from_cameras: true,
            hold_to_straighten: true,
            straighten_on_return: true,
            record_room_every: 6,
            record_minutes: Some(10.0),
            record: None,
            offscreen: None,
            profile: None,
            session_log: true,
        }
    }

    /// Takes `arg` if it is one of the runtime's flags (`value` fetches the flag's value
    /// from the command line); `Ok(false)` if it is not.
    pub fn try_flag(&mut self, arg: &str, value: &mut dyn FnMut(&str) -> Result<String, String>) -> Result<bool, String> {
        match arg {
            "--seconds" => {
                let s: u64 = value(arg)?.parse().map_err(|_| "--seconds needs a whole number".to_string())?;
                if !(1..=MAX_SECONDS).contains(&s) {
                    return Err(format!("--seconds must be between 1 and {MAX_SECONDS}"));
                }
                self.seconds = Some(s);
            }
            "--scale" => {
                let dynamic = match self.scale {
                    RenderScale::Dynamic(d) => d,
                    RenderScale::Fixed(_) => DEFAULT_DYNAMIC,
                };
                self.scale = RenderScale::parse(&value(arg)?, dynamic).map_err(|e| format!("--scale: {e}"))?;
            }
            "--scale-range" => {
                let v = value(arg)?;
                let (min, max) = v.split_once(':').ok_or("--scale-range needs MIN:MAX, for example 0.7:1.4")?;
                let parse = |t: &str| t.trim().parse::<f32>().ok().filter(|s| settings::valid_render_scale(*s));
                let (Some(min), Some(max)) = (parse(min), parse(max)) else {
                    return Err("--scale-range: both ends must be render scales between 0.5 and 2".into());
                };
                if min > max {
                    return Err("--scale-range: MIN must not be above MAX".into());
                }
                let d = self.dynamic_or_default();
                self.scale = RenderScale::Dynamic(DynamicScale { min, max, start: d.start.clamp(min, max), ..d });
            }
            "--gpu-target" => {
                let ms: f32 = value(arg)?.parse().map_err(|_| "--gpu-target needs milliseconds".to_string())?;
                if !(1.0..=20.0).contains(&ms) {
                    return Err("--gpu-target must be between 1 and 20 ms".into());
                }
                self.scale = RenderScale::Dynamic(DynamicScale { target_ms: ms, ..self.dynamic_or_default() });
            }
            "--no-reproject" => self.reproject = false,
            "--mode" => self.mode = Some(value(arg)?.parse()?),
            "--distortion" => {
                self.distortion = match value(arg)?.as_str() {
                    "mesh" => DistortionMethod::Mesh,
                    "pixel" => DistortionMethod::PerPixel,
                    other => return Err(format!("unknown distortion method '{other}'")),
                }
            }
            "--late-latch" => {
                let ms: f64 = value(arg)?.parse().map_err(|_| "--late-latch needs a number".to_string())?;
                if !settings::valid_late_latch_ms(ms) {
                    return Err("--late-latch must be 0 (off) or between 0.5 and 11 ms".into());
                }
                self.late_latch = (ms != 0.0).then(|| Duration::from_secs_f64(ms / 1000.0));
            }
            "--ipd" => {
                let v = value(arg)?;
                self.eye_separation = if v == "calibration" {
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
                self.eye_separation_origin = Origin::Flag;
            }
            "--no-put-on-recentre" => self.recentre_on_put_on = false,
            "--position" | "--no-position" => {
                self.position = arg == "--position";
                self.position_origin = Origin::Flag;
            }
            "--controllers" | "--no-controllers" => self.controllers = arg == "--controllers",
            "--controller-positions" | "--no-controller-positions" => self.controller_positions = arg == "--controller-positions",
            "--tap-heading-from-cameras" | "--no-tap-heading-from-cameras" => self.tap_heading_from_cameras = arg == "--tap-heading-from-cameras",
            "--hold-to-straighten" | "--no-hold-to-straighten" => self.hold_to_straighten = arg == "--hold-to-straighten",
            "--straighten-on-return" | "--no-straighten-on-return" => self.straighten_on_return = arg == "--straighten-on-return",
            "--record-room-frames" => {
                let v = value(arg)?;
                self.record_room_every = match v.as_str() {
                    "all" => 1,
                    "none" => 0,
                    n => n.parse::<u32>().ok().filter(|n| *n >= 1).ok_or_else(|| format!("--record-room-frames: expected all, none or a whole number, not {n}"))?,
                };
            }
            "--record-minutes" => {
                let v = value(arg)?;
                self.record_minutes = match v.as_str() {
                    "none" => None,
                    m => Some(m.parse::<f64>().ok().filter(|m| *m > 0.0).ok_or_else(|| format!("--record-minutes: expected minutes or none, not {m}"))?),
                };
            }
            "--record" => {
                let name = value(arg)?;
                if !crate::record::valid_name(&name) {
                    return Err("--record: use letters, digits, '-', '_' and '.' only (not first)".into());
                }
                self.record = Some(name);
            }
            "--offscreen" => self.offscreen = Some(value(arg)?.into()),
            "--profile" => self.profile = Some(value(arg)?.into()),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The dynamic scale in effect, or the default one.
    fn dynamic_or_default(&self) -> DynamicScale {
        match self.scale {
            RenderScale::Dynamic(d) => d,
            RenderScale::Fixed(_) => DEFAULT_DYNAMIC,
        }
    }

    /// Whether the cameras were asked for explicitly (`--position`), so that a failure to
    /// start them is an error rather than a fall-back to rotation only.
    pub fn cameras_required(&self) -> bool {
        self.position_origin == Origin::Flag && self.position
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str], saved: &Settings) -> Result<(RuntimeArgs, Vec<String>), String> {
        let mut args = RuntimeArgs::from_settings(saved);
        let mut rest = Vec::new();
        let mut it = line.iter().map(|s| s.to_string());
        while let Some(arg) = it.next() {
            let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
            if !args.try_flag(&arg, &mut value)? {
                rest.push(arg);
            }
        }
        Ok((args, rest))
    }

    #[test]
    fn defaults_have_no_time_limit_and_track_position() {
        let (a, rest) = parse(&[], &Settings::default()).unwrap();
        assert_eq!(a.seconds, None);
        assert!(a.position && a.controllers && a.reproject && !a.cameras_required());
        assert_eq!((a.scale, a.late_latch), (RenderScale::Fixed(DEFAULT_SCALE), Some(DEFAULT_LATE_LATCH)));
        assert!(rest.is_empty());
    }

    #[test]
    fn flags_override_the_settings_file_and_unknown_ones_are_left() {
        let saved = Settings {
            eye_separation: Some(EyeSeparation::Fixed(0.058)),
            position: Some(false),
            render_scale: Some(1.2),
            ..Default::default()
        };
        let (a, _) = parse(&[], &saved).unwrap();
        assert_eq!(a.eye_separation, EyeSeparation::Fixed(0.058));
        assert_eq!(a.eye_separation_origin, Origin::Settings);
        assert!(!a.position && a.scale == RenderScale::Fixed(1.2));
        let (a, _) = parse(&["--scale", "auto"], &saved).unwrap();
        assert_eq!(a.scale, RenderScale::Dynamic(DEFAULT_DYNAMIC));
        let (a, _) = parse(&["--scale-range", "0.8:1.2", "--gpu-target", "5"], &saved).unwrap();
        assert_eq!(a.scale, RenderScale::Dynamic(DynamicScale { min: 0.8, max: 1.2, start: 1.0, target_ms: 5.0 }));
        assert!(parse(&["--scale-range", "1.2:0.8"], &saved).is_err());
        assert!(parse(&["--scale", "fast"], &saved).is_err());
        let (a, rest) =
            parse(&["--ipd", "61", "--seed", "7", "--position", "--seconds", "30", "--offscreen", "/tmp/x"], &saved).unwrap();
        assert_eq!(a.eye_separation, EyeSeparation::Fixed(0.061));
        assert!(a.position && a.cameras_required());
        assert_eq!(a.seconds, Some(30));
        assert_eq!(a.offscreen, Some(PathBuf::from("/tmp/x")));
        assert_eq!(rest, vec!["--seed".to_string(), "7".to_string()]);
        assert!(parse(&["--ipd", "40"], &saved).is_err());
        assert!(parse(&["--seconds", "0"], &saved).is_err());
        assert!(parse(&["--late-latch", "0.1"], &saved).is_err());
        assert_eq!(parse(&["--late-latch", "0"], &saved).unwrap().0.late_latch, None);
    }
}
