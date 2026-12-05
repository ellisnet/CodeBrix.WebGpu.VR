//! Test support (feature `testing`, enabled only through other crates'
//! dev-dependencies): the Samsung HMD Odyssey profile, read from its one home in this
//! repository, `src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/` (the file the
//! SamsungOdyssey package ships). Nothing compiled without this feature contains the
//! path or the profile.

use std::sync::Arc;

use crate::HeadsetProfile;

/// The Samsung HMD Odyssey profile's text, exactly as the repository holds it.
pub const ODYSSEY_TEXT: &str =
    include_str!("../../../../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json");

/// The Samsung HMD Odyssey profile, parsed.
pub fn odyssey() -> HeadsetProfile {
    HeadsetProfile::parse(ODYSSEY_TEXT).expect("the Samsung HMD Odyssey profile in the repository is valid")
}

/// [`odyssey`], shared.
pub fn odyssey_shared() -> Arc<HeadsetProfile> {
    Arc::new(odyssey())
}

/// The Odyssey profile's text with `edit` applied to its JSON (for tests that need a
/// variation of a real profile).
pub fn odyssey_edited(edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut v: serde_json::Value = serde_json::from_str(ODYSSEY_TEXT).expect("valid JSON");
    edit(&mut v);
    serde_json::to_string_pretty(&v).expect("serialisable")
}
