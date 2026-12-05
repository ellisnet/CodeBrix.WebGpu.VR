//! The headset profile the tool works with, and the commands about profiles.
//!
//! `--profile FILE` may be given anywhere on the command line (it is taken out before the
//! command's own options are read); without it, the file `CODEBRIX_HMD_PROFILE` names, else
//! the user's `~/.config/hmd/headset.profile.json` (`codebrix_hmd_profile::locate`).
//! Commands that open the headset or the controllers refuse to run without a profile
//! ([`required`]); commands that read a recording use the profile the recording carries,
//! and the located one only for a recording that carries none ([`for_recordings`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use codebrix_hmd_core::{HmdError, HmdResult};
use codebrix_hmd_profile::locate::{self, Located};
use codebrix_hmd_profile::{HeadsetProfile, udev_rules};

/// `--profile FILE`, once taken from the command line.
static EXPLICIT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Takes `--profile FILE` out of `args` (wherever it is).
pub fn take_option(args: &mut Vec<String>) -> Result<(), String> {
    let mut explicit = None;
    while let Some(i) = args.iter().position(|a| a == "--profile") {
        if i + 1 >= args.len() {
            return Err("--profile needs a file".into());
        }
        if explicit.is_some() {
            return Err("--profile given twice".into());
        }
        explicit = Some(PathBuf::from(args.remove(i + 1)));
        args.remove(i);
    }
    let _ = EXPLICIT.set(explicit);
    Ok(())
}

fn explicit() -> Option<&'static Path> {
    EXPLICIT.get().and_then(|p| p.as_deref())
}

fn announce(profile: &HeadsetProfile, located: &Located) {
    println!("Headset profile:  {} (\"{}\", {} from {})", profile.name, profile.id, located.path.display(), located.origin);
    for w in profile.warnings() {
        println!("Profile warning:  {w}");
    }
}

/// The headset profile, required: a command that opens the headset or the controllers
/// cannot run without one (the error says how to supply it).
pub fn required() -> HmdResult<Arc<HeadsetProfile>> {
    let (profile, located) = locate::require(explicit()).map_err(HmdError::InvalidState)?;
    announce(&profile, &located);
    Ok(profile)
}

/// The profile for a recording that carries none, if one is supplied (a recording that
/// carries its own profile is always played back with it).
pub fn for_recordings() -> HmdResult<Option<Arc<HeadsetProfile>>> {
    Ok(locate::find(explicit()).map_err(HmdError::InvalidState)?.map(|(profile, _)| profile))
}

/// Prints which profile a recording is played back with.
pub fn announce_recording(recording: &codebrix_hmd_record::Recording) {
    let p = &recording.header.source.profile;
    println!(
        "Headset profile:  {} (\"{}\", {})",
        p.name,
        p.id,
        if recording.profile_carried { "carried by the recording" } else { "supplied: the recording carries none" }
    );
}

/// `hmd-tool profile`: reads and validates the profile, and checks that this build of the
/// family code can drive what it describes; prints a summary.
pub fn check() -> HmdResult<()> {
    let profile = required()?;
    println!("{}", profile.summary());
    codebrix_hmd_wmr::check_family(&profile)?;
    let mut problems = Vec::new();
    match codebrix_hmd_wmr::camera::CameraModel::from_profile(&profile) {
        Ok(m) => println!(
            "cameras:          {} frames per second; controller frames {}",
            m.frame_rates.iter().map(|r| r.per_second().to_string()).collect::<Vec<_>>().join(" and "),
            m.controller_frame_rate().map_or("none".to_string(), |r| format!("at {} frames per second", r.per_second()))
        ),
        Err(e) => problems.push(format!("cameras: {e}")),
    }
    match codebrix_hmd_wmr::controller::models::controller_models(&profile) {
        Ok(models) => println!(
            "controllers:      {}",
            models.iter().map(|m| format!("{} ({:04x}:{:04x})", m.display_name, m.vendor_id, m.product_id)).collect::<Vec<_>>().join(", ")
        ),
        Err(e) => problems.push(format!("controllers: {e}")),
    }
    match codebrix_hmd_tracking::controller_position::ControllerPositionConfig::for_profile(&profile) {
        Ok((_, warnings)) => warnings.iter().for_each(|w| println!("warning: {w}")),
        Err(e) => problems.push(e),
    }
    if problems.is_empty() {
        println!("this build drives everything the profile describes");
        Ok(())
    } else {
        for p in &problems {
            println!("NOT DRIVEN BY THIS BUILD: {p}");
        }
        Err(HmdError::InvalidState(format!("{} part(s) of the profile cannot be driven by this build", problems.len())))
    }
}

/// `hmd-tool udev-rules [--out FILE]`: writes the udev rules the profile's devices need to
/// standard output, or to FILE.
pub fn write_udev_rules(out: Option<&str>) -> HmdResult<()> {
    let (profile, _) = locate::require(explicit()).map_err(HmdError::InvalidState)?;
    let rules = udev_rules(&profile);
    match out {
        None => print!("{rules}"),
        Some(file) => {
            std::fs::write(file, &rules)?;
            eprintln!("wrote {file} from the headset profile \"{}\"", profile.id);
        }
    }
    Ok(())
}
