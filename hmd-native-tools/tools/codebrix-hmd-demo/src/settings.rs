//! The viewer's persistent settings: a small JSON file under the user's configuration
//! directory, so that values such as the eye separation need not be given on every run.
//!
//! The file is `$XDG_CONFIG_HOME/hmd/settings.json` (when `XDG_CONFIG_HOME` is set to an
//! absolute path), otherwise `$HOME/.config/hmd/settings.json`. It holds one JSON object;
//! every key is optional:
//!
//! ```json
//! {
//!   "eye_separation": 58.0,
//!   "position": true,
//!   "render_scale": 1.4,
//!   "late_latch_ms": 5.5,
//!   "distortion": "pixel",
//!   "reproject": true,
//!   "put_on_recentre": true,
//!   "controllers": true,
//!   "controller_position": true,
//!   "controller_frames": "room",
//!   "controller_exposure_us": 300,
//!   "controller_gain": 255,
//!   "controller_tracking": { "max_reach_m": 1.1, "hold_s": 0.5 }
//! }
//! ```
//!
//! `eye_separation` is millimetres, or `"lenses"` (follow the headset's lens separation)
//! or `"calibration"` (the factory calibration's value). `controller_frames` is `"room"`,
//! `"short"` or `"both"`; `controller_exposure_us` (1 to 9000) and `controller_gain` (16 to
//! 255) set the short-exposure controller frames; they take precedence over the `frames`,
//! `exposure_us` and `gain` keys inside `controller_tracking`. `controller_tracking` is an
//! object with any of the LED tracking's tuning values; the full list, with what each sets,
//! is `codebrix_hmd_tracking::controller_position::ControllerPositionConfig::TUNING_KEYS`, and that
//! crate parses them (`ControllerPositionConfig::apply_json`). They cover the reach limit,
//! confirmation, hold and glide times and speeds, the error test, the controller-to-camera
//! time offset (`time_offset_ms`), frames, exposure and gain, the LED sync (`led_sync`,
//! `led_intensity`, `led_auto_intensity`, the pulse offsets `led_offset_us` for both
//! controllers or `led_offset_left_us` / `led_offset_right_us` for one, and the timesyncs'
//! `led_train_type`), the short frames' acceptance, the check of few-LED poses against the
//! controller's own tilt (`sensor_tilt_below_leds`, `max_sensor_tilt_deg`), the controller
//! orientation filter and the gyroscope-bias teaching from the LED poses, the menu tap's
//! judgement (`tap_*`), the ghost controllers (`ghost_*`; drawn see-through while a
//! controller is parked), hold to straighten and straightening on return (the menu button alignment rule's
//! in-play forms) and the search mode. `--save-settings` writes all of them, so they can be
//! edited in the file. Precedence: built-in defaults (for `controller_tracking`, the
//! headset profile's measured values), then this file, then the command line. A missing file means the defaults; a file that
//! cannot be read, is not valid JSON, or holds a value of the wrong type or out of range
//! is an error; an unknown key is reported and ignored. `hmd-demo --save-settings` writes
//! the values in effect (all keys).

use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use codebrix_hmd_display::DistortionMethod;
use serde_json::{Map, Value, json};

use codebrix_hmd_tracking::controller_position::{ControllerFrames, ControllerPositionConfig};

use crate::{EYE_SEPARATION_RANGE_MM, EyeSeparation};

/// Directory of the settings, under the user's configuration directory.
pub const SETTINGS_DIR: &str = "hmd";
/// File name of the settings inside [`SETTINGS_DIR`].
pub const SETTINGS_FILE: &str = "settings.json";

/// Range of the render scale (eye texture size relative to the panel half).
pub const RENDER_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// Range of a non-zero late-latch margin, milliseconds (0 switches late latching off).
pub const LATE_LATCH_RANGE_MS: std::ops::RangeInclusive<f64> = 0.5..=11.0;

/// The keys a settings file may hold.
const KEYS: [&str; 13] = [
    "eye_separation",
    "position",
    "render_scale",
    "late_latch_ms",
    "distortion",
    "reproject",
    "put_on_recentre",
    "controllers",
    "controller_position",
    "controller_frames",
    "controller_exposure_us",
    "controller_gain",
    "controller_tracking",
];

/// Range of the controller frames' exposure, microseconds.
pub const CONTROLLER_EXPOSURE_RANGE_US: std::ops::RangeInclusive<u16> = 1..=9000;
/// Range of the controller frames' gain: from the driver's minimum, 16 (the cameras'
/// unity gain, [`codebrix_hmd_wmr::camera::MIN_GAIN`]), to 255. The driver raises anything
/// lower to 16, so a lower value is refused here rather than accepted and silently not
/// used.
pub const CONTROLLER_GAIN_RANGE: std::ops::RangeInclusive<u8> = codebrix_hmd_wmr::camera::MIN_GAIN..=255;

/// Whether `scale` is an acceptable render scale.
pub fn valid_render_scale(scale: f32) -> bool {
    RENDER_SCALE_RANGE.contains(&scale)
}

/// Whether `ms` is an acceptable late-latch margin (0: off).
pub fn valid_late_latch_ms(ms: f64) -> bool {
    ms == 0.0 || LATE_LATCH_RANGE_MS.contains(&ms)
}

/// Where the settings file lives, given the values of `XDG_CONFIG_HOME` and `HOME`:
/// `None` if neither gives an absolute directory.
pub fn settings_path(xdg_config_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let absolute = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let config = absolute(xdg_config_home).or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(config.join(SETTINGS_DIR).join(SETTINGS_FILE))
}

/// The settings file's path for this process's environment.
pub fn default_settings_path() -> Option<PathBuf> {
    settings_path(std::env::var_os("XDG_CONFIG_HOME").as_deref(), std::env::var_os("HOME").as_deref())
}

/// Values from a settings file; `None` for a key the file does not hold.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Settings {
    /// Eye separation for the stereo views.
    pub eye_separation: Option<EyeSeparation>,
    /// Whether the head's position is tracked.
    pub position: Option<bool>,
    /// Eye texture size relative to the panel half.
    pub render_scale: Option<f32>,
    /// Late-latch margin before vblank, milliseconds (0: off).
    pub late_latch_ms: Option<f64>,
    /// Lens-correction method.
    pub distortion: Option<DistortionMethod>,
    /// Whether the eye images are reprojected just before presenting.
    pub reproject: Option<bool>,
    /// Whether to recentre when the wear sensor says the headset was put on.
    pub put_on_recentre: Option<bool>,
    /// Whether the motion controllers are used.
    pub controllers: Option<bool>,
    /// Whether the controllers' positions are tracked by their LEDs.
    pub controller_position: Option<bool>,
    /// Which camera frames the LEDs are looked for in.
    pub controller_frames: Option<ControllerFrames>,
    /// Exposure of the short-exposure controller frames, microseconds.
    pub controller_exposure_us: Option<u16>,
    /// Gain of the short-exposure controller frames.
    pub controller_gain: Option<u8>,
    /// The LED tracking's tuning values (defaults for the keys the object leaves out).
    pub controller_tracking: Option<ControllerPositionConfig>,
}

/// A settings file as read: its values and warnings about keys that were ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The file's path.
    pub path: PathBuf,
    /// Its values.
    pub settings: Settings,
    /// Warnings (unknown keys), one line each.
    pub warnings: Vec<String>,
}

impl Settings {
    /// Reads the settings file at `path`: `Ok(None)` if there is none. The
    /// `controller_tracking` keys apply over the library's neutral defaults.
    #[cfg(test)]
    pub fn load(path: &Path) -> Result<Option<Loaded>, String> {
        Self::load_over(path, &ControllerPositionConfig::default())
    }

    /// Reads the settings file at `path` (`Ok(None)` if there is none), the
    /// `controller_tracking` keys applied over `base` (the
    /// headset profile's settings, `ControllerPositionConfig::for_profile`).
    pub fn load_over(path: &Path, base: &ControllerPositionConfig) -> Result<Option<Loaded>, String> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("settings file {}: cannot read it: {e}", path.display())),
        };
        let (settings, warnings) = Self::parse_over(&text, path, base)?;
        Ok(Some(Loaded { path: path.to_path_buf(), settings, warnings }))
    }

    /// Parses the text of a settings file (`path` only names it in messages). Returns the
    /// values and warnings about unknown keys.
    #[cfg(test)]
    pub fn parse(text: &str, path: &Path) -> Result<(Settings, Vec<String>), String> {
        Self::parse_over(text, path, &ControllerPositionConfig::default())
    }

    /// Parses the text of a settings file (`path` only names it in messages), the
    /// `controller_tracking` keys applied over `base`. Returns the values and warnings
    /// about unknown keys.
    pub fn parse_over(text: &str, path: &Path, base: &ControllerPositionConfig) -> Result<(Settings, Vec<String>), String> {
        let file = path.display();
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("settings file {file}: not valid JSON: {e}"))?;
        let Value::Object(map) = value else {
            return Err(format!("settings file {file}: expected a JSON object {{ ... }} at the top level"));
        };
        let wrong = |key: &str, expected: &str, found: &Value| {
            format!("settings file {file}: \"{key}\": expected {expected}, found {found}")
        };
        let boolean = |key: &str| -> Result<Option<bool>, String> {
            match map.get(key) {
                None => Ok(None),
                Some(Value::Bool(b)) => Ok(Some(*b)),
                Some(other) => Err(wrong(key, "true or false", other)),
            }
        };
        let number = |key: &str| -> Result<Option<f64>, String> {
            match map.get(key) {
                None => Ok(None),
                Some(Value::Number(n)) => n.as_f64().map(Some).ok_or_else(|| wrong(key, "a number", &Value::Number(n.clone()))),
                Some(other) => Err(wrong(key, "a number", other)),
            }
        };
        let eye_separation = match map.get("eye_separation") {
            None => None,
            Some(Value::String(s)) if s == "lenses" => Some(EyeSeparation::FollowLenses),
            Some(Value::String(s)) if s == "calibration" => Some(EyeSeparation::Calibration),
            Some(Value::Number(n)) => {
                let mm = n.as_f64().unwrap_or(f64::NAN) as f32;
                if !EYE_SEPARATION_RANGE_MM.contains(&mm) {
                    return Err(format!(
                        "settings file {file}: \"eye_separation\": {n} mm is outside {} to {} mm",
                        EYE_SEPARATION_RANGE_MM.start(),
                        EYE_SEPARATION_RANGE_MM.end()
                    ));
                }
                Some(EyeSeparation::Fixed(mm / 1000.0))
            }
            Some(other) => {
                return Err(wrong("eye_separation", "millimetres, \"lenses\" or \"calibration\"", other));
            }
        };
        let render_scale = number("render_scale")?.map(|v| v as f32);
        if let Some(scale) = render_scale
            && !valid_render_scale(scale)
        {
            return Err(format!("settings file {file}: \"render_scale\": {scale} is outside 0.5 to 2"));
        }
        let late_latch_ms = number("late_latch_ms")?;
        if let Some(ms) = late_latch_ms
            && !valid_late_latch_ms(ms)
        {
            return Err(format!(
                "settings file {file}: \"late_latch_ms\": {ms} must be 0 (off) or between 0.5 and 11"
            ));
        }
        let distortion = match map.get("distortion") {
            None => None,
            Some(Value::String(s)) if s == "pixel" => Some(DistortionMethod::PerPixel),
            Some(Value::String(s)) if s == "mesh" => Some(DistortionMethod::Mesh),
            Some(other) => return Err(wrong("distortion", "\"pixel\" or \"mesh\"", other)),
        };
        let controller_frames = match map.get("controller_frames") {
            None => None,
            Some(Value::String(s)) if ControllerFrames::parse(s).is_some() => ControllerFrames::parse(s),
            Some(other) => return Err(wrong("controller_frames", "\"room\", \"short\" or \"both\"", other)),
        };
        let controller_exposure_us = match number("controller_exposure_us")? {
            None => None,
            Some(v) if v.fract() == 0.0 && v >= 1.0 && v <= f64::from(*CONTROLLER_EXPOSURE_RANGE_US.end()) => Some(v as u16),
            Some(v) => return Err(format!("settings file {file}: \"controller_exposure_us\": {v} must be a whole number from 1 to 9000")),
        };
        let controller_gain = match number("controller_gain")? {
            None => None,
            Some(v) if v.fract() == 0.0 && (f64::from(*CONTROLLER_GAIN_RANGE.start())..=255.0).contains(&v) => Some(v as u8),
            Some(v) => return Err(format!("settings file {file}: \"controller_gain\": {v} must be a whole number from {} to 255", CONTROLLER_GAIN_RANGE.start())),
        };
        let mut tuning_warnings = Vec::new();
        let controller_tracking = match map.get("controller_tracking") {
            None => None,
            Some(v) => {
                let mut c = *base;
                tuning_warnings = c.apply_json(v).map_err(|e| format!("settings file {file}: \"controller_tracking\": {e}"))?;
                Some(c)
            }
        };
        let settings = Settings {
            eye_separation,
            position: boolean("position")?,
            render_scale,
            late_latch_ms,
            distortion,
            reproject: boolean("reproject")?,
            put_on_recentre: boolean("put_on_recentre")?,
            controllers: boolean("controllers")?,
            controller_position: boolean("controller_position")?,
            controller_frames,
            controller_exposure_us,
            controller_gain,
            controller_tracking,
        };
        let mut warnings: Vec<String> = map
            .keys()
            .filter(|k| !KEYS.contains(&k.as_str()))
            .map(|k| format!("settings file {file}: unknown key \"{k}\" ignored"))
            .collect();
        warnings.extend(tuning_warnings.into_iter().map(|w| format!("settings file {file}: {w}")));
        Ok((settings, warnings))
    }

    /// A short description of the values the file holds, for the startup line.
    pub fn describe(self) -> String {
        let mut parts = Vec::new();
        match self.eye_separation {
            Some(EyeSeparation::Fixed(m)) => parts.push(format!("eye separation {:.1} mm", m * 1000.0)),
            Some(EyeSeparation::Calibration) => parts.push("eye separation from the calibration".to_string()),
            Some(EyeSeparation::FollowLenses) => parts.push("eye separation following the lenses".to_string()),
            None => {}
        }
        if let Some(p) = self.position {
            parts.push(format!("position {}", if p { "on" } else { "off" }));
        }
        if let Some(s) = self.render_scale {
            parts.push(format!("render scale {s:.2}"));
        }
        if let Some(ms) = self.late_latch_ms {
            parts.push(format!("late latch {ms:.1} ms"));
        }
        if let Some(d) = self.distortion {
            parts.push(format!("distortion {}", distortion_name(d)));
        }
        if let Some(r) = self.reproject {
            parts.push(format!("reprojection {}", if r { "on" } else { "off" }));
        }
        if let Some(r) = self.put_on_recentre {
            parts.push(format!("put-on recentre {}", if r { "on" } else { "off" }));
        }
        if let Some(c) = self.controllers {
            parts.push(format!("controllers {}", if c { "on" } else { "off" }));
        }
        if let Some(c) = self.controller_position {
            parts.push(format!("controller position tracking {}", if c { "on" } else { "off" }));
        }
        if let Some(f) = self.controller_frames {
            parts.push(format!("controller frames {}", f.name()));
        }
        if let Some(e) = self.controller_exposure_us {
            parts.push(format!("controller exposure {e} us"));
        }
        if let Some(g) = self.controller_gain {
            parts.push(format!("controller gain {g}"));
        }
        if self.controller_tracking.is_some() {
            parts.push("controller tracking tuning".to_string());
        }
        if parts.is_empty() { "no values".to_string() } else { parts.join(", ") }
    }

    /// The settings as the JSON object written to the file (only the keys that are set).
    pub fn to_json(self) -> Value {
        let round = |v: f64, digits: i32| {
            let k = 10f64.powi(digits);
            (v * k).round() / k
        };
        let mut map = Map::new();
        if let Some(e) = self.eye_separation {
            let v = match e {
                EyeSeparation::FollowLenses => json!("lenses"),
                EyeSeparation::Calibration => json!("calibration"),
                EyeSeparation::Fixed(m) => json!(round(f64::from(m) * 1000.0, 2)),
            };
            map.insert("eye_separation".into(), v);
        }
        if let Some(p) = self.position {
            map.insert("position".into(), json!(p));
        }
        if let Some(s) = self.render_scale {
            map.insert("render_scale".into(), json!(round(f64::from(s), 3)));
        }
        if let Some(ms) = self.late_latch_ms {
            map.insert("late_latch_ms".into(), json!(round(ms, 3)));
        }
        if let Some(d) = self.distortion {
            map.insert("distortion".into(), json!(distortion_name(d)));
        }
        if let Some(r) = self.reproject {
            map.insert("reproject".into(), json!(r));
        }
        if let Some(r) = self.put_on_recentre {
            map.insert("put_on_recentre".into(), json!(r));
        }
        if let Some(c) = self.controllers {
            map.insert("controllers".into(), json!(c));
        }
        if let Some(c) = self.controller_position {
            map.insert("controller_position".into(), json!(c));
        }
        if let Some(f) = self.controller_frames {
            map.insert("controller_frames".into(), json!(f.name()));
        }
        if let Some(e) = self.controller_exposure_us {
            map.insert("controller_exposure_us".into(), json!(e));
        }
        if let Some(g) = self.controller_gain {
            map.insert("controller_gain".into(), json!(g));
        }
        if let Some(c) = self.controller_tracking {
            map.insert("controller_tracking".into(), c.to_json());
        }
        Value::Object(map)
    }

    /// Writes the settings to `path` (creating its directory): first into a temporary
    /// file in the same directory, then renamed over the old file, so that an interrupted
    /// write never leaves a half-written file. Returns the text written.
    pub fn save(self, path: &Path) -> Result<String, String> {
        let text = serde_json::to_string_pretty(&self.to_json()).map_err(|e| e.to_string())? + "\n";
        let dir = path.parent().ok_or_else(|| format!("{}: no directory", path.display()))?;
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let name = path.file_name().map_or_else(|| SETTINGS_FILE.into(), |n| n.to_string_lossy().into_owned());
        let temporary = dir.join(format!(".{name}.tmp-{}", std::process::id()));
        let write = || -> std::io::Result<()> {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temporary, path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&temporary);
            format!("cannot write {}: {e}", path.display())
        })?;
        Ok(text)
    }
}

/// The settings-file name of a lens-correction method.
pub fn distortion_name(method: DistortionMethod) -> &'static str {
    match method {
        DistortionMethod::PerPixel => "pixel",
        DistortionMethod::Mesh => "mesh",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty directory under the system's temporary directory, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!("hmd-demo-settings-test-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn parse(text: &str) -> Result<(Settings, Vec<String>), String> {
        Settings::parse(text, Path::new("/x/settings.json"))
    }

    #[test]
    fn valid_files_are_parsed() {
        let (s, warnings) = parse(
            r#"{"eye_separation": 58, "position": false, "render_scale": 1.2, "late_latch_ms": 0,
                "distortion": "mesh", "reproject": false, "put_on_recentre": false, "controllers": false}"#,
        )
        .unwrap();
        assert!(warnings.is_empty());
        assert_eq!(s.eye_separation, Some(EyeSeparation::Fixed(0.058)));
        assert_eq!(s.position, Some(false));
        assert_eq!(s.render_scale, Some(1.2));
        assert_eq!(s.late_latch_ms, Some(0.0));
        assert_eq!(s.distortion, Some(DistortionMethod::Mesh));
        assert_eq!(s.reproject, Some(false));
        assert_eq!(s.put_on_recentre, Some(false));
        assert_eq!(s.controllers, Some(false));
        assert_eq!(parse(r#"{"eye_separation": "lenses"}"#).unwrap().0.eye_separation, Some(EyeSeparation::FollowLenses));
        assert_eq!(
            parse(r#"{"eye_separation": "calibration"}"#).unwrap().0.eye_separation,
            Some(EyeSeparation::Calibration)
        );
        assert_eq!(parse("{}").unwrap().0, Settings::default());
    }

    #[test]
    fn bad_files_are_errors_naming_the_file_and_key() {
        let not_json = parse("{ eye_separation: 58 }").unwrap_err();
        assert!(not_json.contains("/x/settings.json") && not_json.contains("not valid JSON"), "{not_json}");
        assert!(parse("[58]").unwrap_err().contains("JSON object"));
        let wrong_type = parse(r#"{"position": "yes"}"#).unwrap_err();
        assert!(wrong_type.contains("\"position\"") && wrong_type.contains("/x/settings.json"), "{wrong_type}");
        assert!(parse(r#"{"eye_separation": "wide"}"#).unwrap_err().contains("\"eye_separation\""));
        assert!(parse(r#"{"distortion": "fisheye"}"#).unwrap_err().contains("\"distortion\""));
        assert!(parse(r#"{"render_scale": "1.4"}"#).unwrap_err().contains("\"render_scale\""));
        assert!(parse(r#"{"controllers": 1}"#).unwrap_err().contains("\"controllers\""));
    }

    #[test]
    fn out_of_range_values_are_errors() {
        assert!(parse(r#"{"eye_separation": 45}"#).unwrap_err().contains("outside"));
        assert!(parse(r#"{"eye_separation": 81}"#).unwrap_err().contains("outside"));
        assert!(parse(r#"{"render_scale": 2.5}"#).unwrap_err().contains("\"render_scale\""));
        assert!(parse(r#"{"late_latch_ms": 0.2}"#).unwrap_err().contains("\"late_latch_ms\""));
        assert!(parse(r#"{"late_latch_ms": 12}"#).unwrap_err().contains("\"late_latch_ms\""));
    }

    #[test]
    fn unknown_keys_are_warned_about_and_ignored() {
        let (s, warnings) = parse(r#"{"eye_separation": 60.5, "colour": "blue"}"#).unwrap();
        assert_eq!(s.eye_separation, Some(EyeSeparation::Fixed(0.0605)));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("\"colour\""), "{}", warnings[0]);
    }

    #[test]
    fn path_follows_xdg_config_home_then_home() {
        let p = settings_path(Some(OsStr::new("/cfg")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/cfg/hmd/settings.json")));
        let p = settings_path(None, Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/hmd/settings.json")));
        // Empty or relative XDG_CONFIG_HOME is ignored, as the specification says.
        let p = settings_path(Some(OsStr::new("")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/hmd/settings.json")));
        let p = settings_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/hmd/settings.json")));
        assert_eq!(settings_path(None, None), None);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = TempDir::new("round-trip");
        let path = dir.0.join(SETTINGS_DIR).join(SETTINGS_FILE);
        assert_eq!(Settings::load(&path).unwrap(), None);
        let saved = Settings {
            eye_separation: Some(EyeSeparation::Fixed(0.058)),
            position: Some(true),
            render_scale: Some(1.4),
            late_latch_ms: Some(5.5),
            distortion: Some(DistortionMethod::PerPixel),
            reproject: Some(true),
            put_on_recentre: Some(false),
            controllers: Some(false),
            controller_position: Some(true),
            controller_frames: Some(ControllerFrames::Both),
            controller_exposure_us: Some(320),
            controller_gain: Some(200),
            controller_tracking: Some(ControllerPositionConfig { exposure_us: 320, gain: 200, frames: ControllerFrames::Both, ..ControllerPositionConfig::default() }),
        };
        let text = saved.save(&path).unwrap();
        assert!(text.contains("\"controller_frames\": \"both\""), "{text}");
        assert!(text.contains("\"controllers\": false"), "{text}");
        assert!(text.contains("\"eye_separation\": 58.0"), "{text}");
        assert!(text.contains("\"render_scale\": 1.4,"), "{text}");
        let loaded = Settings::load(&path).unwrap().unwrap();
        assert!(loaded.warnings.is_empty());
        assert_eq!(loaded.settings, saved);
        // Saving again replaces the file; no temporary file is left behind.
        Settings { eye_separation: Some(EyeSeparation::FollowLenses), ..saved }.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap().unwrap().settings.eye_separation, Some(EyeSeparation::FollowLenses));
        let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from(SETTINGS_FILE)]);
    }

    #[test]
    fn controller_tracking_keys_are_checked() {
        let parse = |text: &str| Settings::parse(text, Path::new("s.json"));
        let (s, w) = parse(r#"{"controller_position": false, "controller_frames": "short", "controller_exposure_us": 250, "controller_gain": 255}"#).unwrap();
        assert!(w.is_empty());
        assert_eq!(s.controller_position, Some(false));
        assert_eq!(s.controller_frames, Some(ControllerFrames::Short));
        assert_eq!((s.controller_exposure_us, s.controller_gain), (Some(250), Some(255)));
        assert!(parse(r#"{"controller_frames": "long"}"#).unwrap_err().contains("controller_frames"));
        assert!(parse(r#"{"controller_exposure_us": 0}"#).is_err());
        assert!(parse(r#"{"controller_exposure_us": 12.5}"#).is_err());
        assert!(parse(r#"{"controller_gain": 300}"#).is_err());
        // Below the driver's minimum of 16 (unity gain): refused, not silently raised.
        assert!(parse(r#"{"controller_gain": 8}"#).unwrap_err().contains("from 16 to 255"));
        assert!(parse(r#"{"controller_gain": 16}"#).is_ok());
        // The tuning object: values set, unknown keys reported, bad values refused.
        let (s, w) = parse(r#"{"controller_tracking": {"max_reach_m": 1.15, "hold_s": 0.8, "wobble": 1}}"#).unwrap();
        let c = s.controller_tracking.unwrap();
        assert!((c.tracker.max_reach - 1.15).abs() < 1e-9 && (c.smoothing.hold - 0.8).abs() < 1e-9);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(parse(r#"{"controller_tracking": {"max_reach_m": -1}}"#).is_err());
        assert!(parse(r#"{"controller_tracking": 3}"#).is_err());
        // Every tuning value round-trips through the file.
        let mut all = ControllerPositionConfig::default();
        all.apply_json(&all.to_json()).unwrap();
        assert_eq!(all, ControllerPositionConfig::default());
    }

    #[test]
    fn unreadable_settings_are_an_error() {
        let dir = TempDir::new("unreadable");
        // A directory where the file should be cannot be read as a file.
        let path = dir.0.join(SETTINGS_FILE);
        fs::create_dir_all(&path).unwrap();
        assert!(Settings::load(&path).unwrap_err().contains("cannot read"));
    }
}
