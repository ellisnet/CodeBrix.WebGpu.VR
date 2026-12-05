//! Headset profiles: everything specific to one headset MODEL (and its controllers) as
//! JSON data, read and validated here, so that the rest of the library implements
//! PROTOCOL FAMILIES and never names a model.
//!
//! A profile holds facts (device identifiers, report layouts, display and camera facts,
//! the tracking defaults and quirks of the model), short command lists from a
//! closed vocabulary, and the NAMES of the procedures the family code runs (the read-out
//! of the stored calibration, the camera frame layout, the controllers' report layout and
//! LED sync), with their parameters. Procedures stay Rust code: a profile selects and
//! parameterises them, it cannot describe a new one. Per-USER settings (eye separation,
//! comfort) are never in a profile; per-DEVICE calibration that the device supplies is
//! never copied into it (the profile names the read-out procedure), but a model that
//! cannot supply its calibration writes the whole model-independent calibration inline
//! ([`inline`]).
//!
//! The schema is described field by field in `hmd-native-tools/specs/headset-profile-schema.md`
//! (schema version [`SCHEMA_VERSION`]); the provenance of each fact of a model (from a
//! reference driver, measured on the hardware, inferred or chosen) is in its profile's
//! `notes`, keyed by the field's path. [`HeadsetProfile::parse`] is the one
//! reader: the managed side passes the profile's text through unchanged and this crate
//! validates it. Every refusal is a [`ProfileError`] naming the JSON path and the class of
//! mistake; fields the schema does not know are reported as warnings
//! ([`HeadsetProfile::warnings`]), never silently ignored.
//!
//! Also here: the udev rules a profile's devices need ([`udev_rules`]) and how the
//! maintainer tools find a profile ([`locate`]).
//!
//! The modules, in reading order: this file ([`HeadsetProfile`] and its top-level
//! reading), `model` (the typed sections and their validation), `read` (the JSON reading
//! helpers that name the path of every mistake), `error`, [`inline`] (the inline
//! calibration form), `udev` and [`locate`]; `testing` (feature `testing`) gives tests the
//! Samsung HMD Odyssey profile. The profile itself lives outside this crate, in
//! `src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/` of the repository.

#![warn(missing_docs)]

mod error;
pub mod inline;
pub mod locate;
mod model;
mod read;
#[cfg(feature = "testing")]
pub mod testing;
mod udev;

use std::sync::Arc;

use serde_json::Value;

pub use codebrix_hmd_core::{ControllerButton, LensSeparationScale, PanelScanout};
pub use error::{ProfileError, ProfileErrorKind, ProfileResult};
pub use model::{
    Bus, ButtonBit, ByteMask, CamerasSection, CommandDevice, CommandStep, ControlReports, ControllerCalibrationProcedure,
    ControllerCalibrationSource, ControllerConnection, ControllerFrames, ControllerModel, ControllerReportLayout,
    ControllersSection, DeviceId, DisplaySection, EdidMatch, ExposureGain, EyeLayout, FrameKind, FrameLayoutProcedure,
    FrameTransport, HeadsetCalibrationProcedure, HeadsetCalibrationSource, HeadsetSection, ImuNoiseFigures, LedModelSource,
    LedSyncProcedure, LensSeparationReport, MetadataRow, MotionSensorProcedure, NativeMode, OutputMatch, ProfileStatus,
    ProtocolFamily, PulseModel, TrackingSection, UsbEndpoint, VolumeButtonsReport, WearSensorReport,
};
pub use udev::udev_rules;

use error::ProfileErrorKind as K;
use read::{Obj, Warnings};

/// The schema version this library reads.
pub const SCHEMA_VERSION: u32 = 1;

/// A validated headset profile: the original text and what it says, typed.
///
/// Cheap to share: wrap it in an [`Arc`] ([`HeadsetProfile::parse_shared`]).
#[derive(Debug, Clone, PartialEq)]
pub struct HeadsetProfile {
    text: Arc<str>,
    /// The schema version the profile is written in ([`SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Short identifier, lower-case letters, digits and hyphens (file names, logs).
    pub id: String,
    /// The model's name as shown to people (for example `Samsung HMD Odyssey`).
    pub name: String,
    /// The manufacturer, if given.
    pub manufacturer: Option<String>,
    /// A longer description of the model and its controllers.
    pub model: String,
    /// The protocol family that drives it.
    pub protocol_family: ProtocolFamily,
    /// Whether it was proven on the hardware.
    pub status: ProfileStatus,
    /// More about the status, if given.
    pub status_text: Option<String>,
    /// The headset's devices and control protocol.
    pub headset: HeadsetSection,
    /// The display.
    pub display: DisplaySection,
    /// Where the headset's calibration comes from.
    pub calibration: HeadsetCalibrationSource,
    /// The tracking cameras, if the model has them.
    pub cameras: Option<CamerasSection>,
    /// The motion controllers, if the model has them.
    pub controllers: Option<ControllersSection>,
    /// Tracking defaults and quirks measured for the model.
    pub tracking: TrackingSection,
    /// Provenance of the facts, by JSON path (the `notes` object; never interpreted).
    pub notes: Vec<(String, String)>,
    warnings: Vec<String>,
}

impl HeadsetProfile {
    /// Parses and validates a profile.
    ///
    /// The schema version and the protocol family are checked first, so that a profile
    /// for a newer schema or another family is refused for that reason, whatever else it
    /// holds.
    pub fn parse(text: &str) -> ProfileResult<Self> {
        let root: Value = serde_json::from_str(text).map_err(|e| ProfileError::new("", K::NotJson, format!("not valid JSON: {e}")))?;
        let warnings = Warnings::default();
        let o = Obj::new(&root, "", &warnings).map_err(|e| ProfileError::new("", K::NotJson, e.message))?;

        let version = o.req("schemaVersion")?;
        let schema_version = read::whole_at(version, "schemaVersion", 0, i64::from(u32::MAX))
            .map_err(|e| if e.kind == K::OutOfRange { ProfileError::new("schemaVersion", K::Invalid, "must be a whole number, zero or more") } else { e })?
            as u32;
        if schema_version > SCHEMA_VERSION {
            return Err(ProfileError::new(
                "schemaVersion",
                K::SchemaTooNew,
                format!("the profile is written for schema version {schema_version}; this library reads version {SCHEMA_VERSION} (a newer library is needed)"),
            ));
        }
        if schema_version < SCHEMA_VERSION {
            return Err(ProfileError::new(
                "schemaVersion",
                K::SchemaTooOld,
                format!("schema version {schema_version} is not read by this library, which reads version {SCHEMA_VERSION}"),
            ));
        }
        let family_value = o.req("protocolFamily")?;
        let protocol_family = read::name_at(family_value, "protocolFamily", model::FAMILIES, K::UnsupportedFamily)
            .map_err(|e| if e.kind == K::UnsupportedFamily { ProfileError::new("protocolFamily", K::UnsupportedFamily, format!("{} : no native support for it in this library", e.message)) } else { e })?;

        let id = o.string("id")?;
        if id.len() > 64 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') || id.starts_with('-') {
            return Err(ProfileError::new("id", K::Invalid, format!("\"{id}\" must be 1 to 64 lower-case letters, digits and hyphens, not starting with a hyphen")));
        }
        let name = o.string("name")?;
        let manufacturer = o.opt_string("manufacturer")?;
        let model_text = o.string("model")?;
        let status = o.name("status", &[("supported", ProfileStatus::Supported), ("untested", ProfileStatus::Untested)], K::UnknownValue)?;
        let status_text = o.opt_string("statusText")?;
        let headset = model::headset_section(&o)?;
        let display = model::display_section(&o)?;
        let calibration = model::calibration_section(&o)?;
        let cameras = model::cameras_section(&o)?;
        let controllers = model::controllers_section(&o, cameras.as_ref())?;
        let tracking = model::tracking_section(&o)?;
        let notes = read_notes(&o, &root)?;
        o.done();
        Ok(Self {
            text: Arc::from(text),
            schema_version,
            id,
            name,
            manufacturer,
            model: model_text,
            protocol_family,
            status,
            status_text,
            headset,
            display,
            calibration,
            cameras,
            controllers,
            tracking,
            notes,
            warnings: warnings.take(),
        })
    }

    /// [`parse`](Self::parse), shared.
    pub fn parse_shared(text: &str) -> ProfileResult<Arc<Self>> {
        Self::parse(text).map(Arc::new)
    }

    /// The profile exactly as it was given.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// What the loader noticed but accepted: fields the schema does not know, notes about
    /// fields that do not exist. Each line names the JSON path.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// One line per fact a validation summary shows: name, model, family, status, then
    /// every warning.
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} ({}): protocol family {}, schema version {}, {}",
            self.name,
            self.id,
            self.protocol_family.name(),
            self.schema_version,
            match self.status {
                ProfileStatus::Supported => "supported",
                ProfileStatus::Untested => "UNTESTED: not a claim of support",
            }
        );
        for w in &self.warnings {
            s.push_str("\nwarning: ");
            s.push_str(w);
        }
        s
    }
}

/// Reads the `notes` object: string values only; a key that names no field of the
/// document is a warning.
fn read_notes(o: &Obj, root: &Value) -> ProfileResult<Vec<(String, String)>> {
    let Some(v) = o.opt("notes") else { return Ok(Vec::new()) };
    let Value::Object(map) = v else {
        return Err(ProfileError::new("notes", K::WrongType, format!("expected an object, found {}", read::kind_of(v))));
    };
    let mut notes = Vec::new();
    for (key, value) in map {
        let text = read::string_at(value, &format!("notes.{key}"))?;
        if resolve_path(root, key).is_none() {
            o.warnings().push(format!("notes.{key}: names no field of the profile"));
        }
        notes.push((key.clone(), text));
    }
    Ok(notes)
}

/// The value at a dotted path (`a.b[2].c`), if there is one.
fn resolve_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut v = root;
    for part in path.split('.') {
        let (key, indexes) = match part.find('[') {
            Some(i) => (&part[..i], &part[i..]),
            None => (part, ""),
        };
        if !key.is_empty() {
            v = v.get(key)?;
        }
        for index in indexes.split('[').skip(1) {
            v = v.get(index.strip_suffix(']')?.parse::<usize>().ok()?)?;
        }
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve() {
        let v = serde_json::json!({ "a": { "b": [1, { "c": 2 }] } });
        assert_eq!(resolve_path(&v, "a.b[1].c"), Some(&serde_json::json!(2)));
        assert!(resolve_path(&v, "a.x").is_none());
        assert!(resolve_path(&v, "a.b[5]").is_none());
    }
}
