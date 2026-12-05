//! A recording is a headset: it carries the profile it was made with and is played back
//! as that headset; a recording made before recordings carried their profile is opened
//! only with a profile supplied for it. The synthetic headset is a model with a profile
//! of its own.

use std::fs;
use std::path::{Path, PathBuf};

use codebrix_hmd_profile::{ProfileStatus, testing};
use codebrix_hmd_record::synthetic::{SyntheticConfig, generate, profile};
use codebrix_hmd_record::{PROFILE_FILE, Recording, RecordingWriter, Replay, ReplayPace, SensorSource, WriterOptions};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn write(dir: &Path) {
    let synthetic = generate(&SyntheticConfig { seconds: 0.5, image_size: [96, 72], ..SyntheticConfig::default() });
    let mut writer = RecordingWriter::create(dir, &synthetic.info, &synthetic.calibration_json, &WriterOptions::default()).unwrap();
    for event in &synthetic.events {
        writer.push(event.clone()).unwrap();
    }
    writer.finish(serde_json::json!({})).unwrap();
}

#[test]
fn the_synthetic_headset_has_a_valid_profile_of_its_own() {
    let p = profile();
    assert!(p.warnings().is_empty(), "{:?}", p.warnings());
    assert_eq!((p.id.as_str(), p.status), ("synthetic-test-headset", ProfileStatus::Untested));
    let synthetic = generate(&SyntheticConfig { seconds: 0.2, image_size: [96, 72], ..SyntheticConfig::default() });
    assert_eq!(synthetic.info.profile.id, "synthetic-test-headset");
    assert_eq!(synthetic.info.model, "Synthetic headset");
}

#[test]
fn a_recording_carries_its_profile_and_is_played_back_with_it() {
    let dir = scratch("profile-carried");
    write(&dir);
    // The profile file is the source's profile, byte for byte.
    assert_eq!(fs::read_to_string(dir.join(PROFILE_FILE)).unwrap(), profile().text());
    let header: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("header.json")).unwrap()).unwrap();
    assert_eq!(header["source"]["profile"]["id"], "synthetic-test-headset");
    // Opened without a fallback, and with another profile offered: its own is used.
    let recording = Recording::open(&dir, None).unwrap();
    assert!(recording.profile_carried);
    assert_eq!(recording.header.source.profile.id, "synthetic-test-headset");
    let odyssey = testing::odyssey_shared();
    let replay = Replay::open(&dir, ReplayPace::AsFastAsPossible, Some(&odyssey)).unwrap();
    assert_eq!(replay.profile().id, "synthetic-test-headset");
}

#[test]
fn a_recording_without_a_profile_needs_one_supplied() {
    let dir = scratch("profile-missing");
    write(&dir);
    fs::remove_file(dir.join(PROFILE_FILE)).unwrap();
    let e = Recording::open(&dir, None).unwrap_err().to_string();
    assert!(e.contains("carries no headset profile") && e.contains("--profile FILE"), "{e}");
    let odyssey = testing::odyssey_shared();
    let recording = Recording::open(&dir, Some(&odyssey)).unwrap();
    assert!(!recording.profile_carried);
    assert_eq!(recording.header.source.profile.id, "samsung-hmd-odyssey");
    // A damaged profile file is refused with its path named, never replaced.
    fs::write(dir.join(PROFILE_FILE), "{ not json").unwrap();
    let e = Recording::open(&dir, Some(&odyssey)).unwrap_err().to_string();
    assert!(e.contains(PROFILE_FILE) && e.contains("not valid JSON"), "{e}");
}
