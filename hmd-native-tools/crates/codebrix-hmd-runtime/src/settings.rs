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
//!   "controllers": true
//! }
//! ```
//!
//! `eye_separation` is millimetres, or `"lenses"` (follow the headset's lens separation)
//! or `"calibration"` (the factory calibration's value). Precedence: built-in defaults,
//! then this file, then the command line. A missing file means the defaults; a file that
//! cannot be read, is not valid JSON, or holds a value of the wrong type or out of range
//! is an error; an unknown key is reported and ignored. `--save-settings` (in applications
//! that offer it) writes the values in effect (all keys).
//!
//! The file is shared by every application on the runtime and with `hmd-demo`: the eight
//! keys above mean the same there. `hmd-demo` also reads and writes keys of its own
//! (`controller_position`, `controller_frames`, `controller_exposure_us`,
//! `controller_gain`, `controller_tracking`), which this parser reports as unknown and
//! ignores. An application's own settings belong in a file of its own next to it (see
//! [`app_settings_path`]).

use std::ffi::OsStr;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use codebrix_hmd_display::DistortionMethod;
use serde_json::{Map, Value, json};

/// Range accepted for the eye separation, in millimetres (CHOSEN). Wider than the headset's
/// IPD dial range (about 60.7 to 71.6 mm on the development Odyssey: OBSERVED, read from the
/// dial at its two end stops; see the lens-separation decoding in `codebrix_hmd_wmr::control`
/// and the profile's `headset.controlReports.lensSeparation`): a viewer's eyes need not be
/// where the lenses can go.
pub const EYE_SEPARATION_RANGE_MM: std::ops::RangeInclusive<f32> = 50.0..=80.0;

/// Where the eye separation used for the stereo views comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EyeSeparation {
    /// The headset's lens separation (IPD dial); the calibration's value until the dial
    /// first reports.
    FollowLenses,
    /// The factory calibration's eye separation.
    Calibration,
    /// A fixed value, metres.
    Fixed(f32),
}

impl EyeSeparation {
    /// The eye separation (metres) to aim for, given the calibration's and the newest
    /// lens separation.
    pub fn target(self, calibrated: f32, lens: Option<f32>) -> f32 {
        match self {
            EyeSeparation::FollowLenses => lens.unwrap_or(calibrated),
            EyeSeparation::Calibration => calibrated,
            EyeSeparation::Fixed(m) => m,
        }
    }

    /// A description for the start-up lines.
    pub fn describe(self, calibrated: f32) -> String {
        match self {
            EyeSeparation::FollowLenses => format!(
                "following the lens separation (the calibration's {:.1} mm until the dial reports)",
                calibrated * 1000.0
            ),
            EyeSeparation::Calibration => format!("{:.1} mm, from the calibration", calibrated * 1000.0),
            EyeSeparation::Fixed(m) => format!("{:.1} mm", m * 1000.0),
        }
    }
}

/// Directory (under the user's configuration directory) and file name of the settings.
pub const SETTINGS_DIR: &str = "hmd";
/// File name of the settings inside [`SETTINGS_DIR`].
pub const SETTINGS_FILE: &str = "settings.json";

/// Range of the render scale (eye texture size relative to the panel half).
pub const RENDER_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;
/// Range of a non-zero late-latch margin, milliseconds (0 switches late latching off).
pub const LATE_LATCH_RANGE_MS: std::ops::RangeInclusive<f64> = 0.5..=11.0;

/// The keys a settings file may hold.
const KEYS: [&str; 8] = [
    "eye_separation",
    "position",
    "render_scale",
    "late_latch_ms",
    "distortion",
    "reproject",
    "put_on_recentre",
    "controllers",
];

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

/// The path of an application's own settings file `file_name` (for example
/// `my-game.json`), next to the shared settings file.
pub fn app_settings_path(file_name: &str) -> Option<PathBuf> {
    default_settings_path().and_then(|p| p.parent().map(|d| d.join(file_name)))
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
    /// Reads the settings file at `path`: `Ok(None)` if there is none.
    pub fn load(path: &Path) -> Result<Option<Loaded>, String> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("settings file {}: cannot read it: {e}", path.display())),
        };
        let (settings, warnings) = Self::parse(&text, path)?;
        Ok(Some(Loaded { path: path.to_path_buf(), settings, warnings }))
    }

    /// Parses the text of a settings file (`path` only names it in messages). Returns the
    /// values and warnings about unknown keys.
    pub fn parse(text: &str, path: &Path) -> Result<(Settings, Vec<String>), String> {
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
        let settings = Settings {
            eye_separation,
            position: boolean("position")?,
            render_scale,
            late_latch_ms,
            distortion,
            reproject: boolean("reproject")?,
            put_on_recentre: boolean("put_on_recentre")?,
            controllers: boolean("controllers")?,
        };
        let warnings = map
            .keys()
            .filter(|k| !KEYS.contains(&k.as_str()))
            .map(|k| format!("settings file {file}: unknown key \"{k}\" ignored"))
            .collect();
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
            let dir = std::env::temp_dir().join(format!("hmd-runtime-settings-test-{tag}-{}-{nanos}", std::process::id()));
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
        };
        let text = saved.save(&path).unwrap();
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
    fn unreadable_settings_are_an_error() {
        let dir = TempDir::new("unreadable");
        // A directory where the file should be cannot be read as a file.
        let path = dir.0.join(SETTINGS_FILE);
        fs::create_dir_all(&path).unwrap();
        assert!(Settings::load(&path).unwrap_err().contains("cannot read"));
    }
}
