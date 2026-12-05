//! How a maintainer tool finds the headset profile to use. An application never needs
//! this: it hands the library the profile's text itself.
//!
//! In this order: the file given on the command line (`--profile FILE`); else the file
//! named by the environment variable [`PROFILE_ENV`] (when set and not empty); else the
//! user's own profile, [`USER_PROFILE_FILE`] in the `hmd` configuration folder
//! (`$XDG_CONFIG_HOME/hmd/`, or `~/.config/hmd/` when `XDG_CONFIG_HOME` is unset, empty or
//! not absolute), when that file exists. With none of these, [`require`] refuses with
//! [`HOW_TO_SUPPLY`].

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::HeadsetProfile;

/// The environment variable that names a profile file.
pub const PROFILE_ENV: &str = "CODEBRIX_HMD_PROFILE";

/// The file name of the user's own profile in the `hmd` configuration folder.
pub const USER_PROFILE_FILE: &str = "headset.profile.json";

/// What to do when no profile is found.
pub const HOW_TO_SUPPLY: &str = "no headset profile: give one with --profile FILE, or set the environment variable \
CODEBRIX_HMD_PROFILE to its path, or copy it to ~/.config/hmd/headset.profile.json ($XDG_CONFIG_HOME/hmd/ when that \
is set). The profile of a supported headset model ships in that model's package, in its profiles/ folder.";

/// Where a profile was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOrigin {
    /// `--profile FILE`.
    CommandLine,
    /// The environment variable [`PROFILE_ENV`].
    Environment,
    /// The user's own profile file.
    UserConfig,
    /// Carried by a recording (its `profile.json`).
    Recording,
}

impl fmt::Display for ProfileOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CommandLine => "--profile",
            Self::Environment => PROFILE_ENV,
            Self::UserConfig => "the user's profile",
            Self::Recording => "the recording",
        })
    }
}

/// A profile file found by [`locate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// The file.
    pub path: PathBuf,
    /// How it was found.
    pub origin: ProfileOrigin,
}

/// The user's own profile file's path (whether or not it exists).
pub fn user_profile_path() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".config")))?;
    Some(config.join("hmd").join(USER_PROFILE_FILE))
}

/// Finds the profile file to use (see the module documentation); `None` when there is
/// none.
pub fn locate(explicit: Option<&Path>) -> Option<Located> {
    if let Some(path) = explicit {
        return Some(Located { path: path.to_path_buf(), origin: ProfileOrigin::CommandLine });
    }
    if let Some(path) = std::env::var_os(PROFILE_ENV).filter(|v| !v.is_empty()) {
        return Some(Located { path: PathBuf::from(path), origin: ProfileOrigin::Environment });
    }
    user_profile_path().filter(|p| p.is_file()).map(|path| Located { path, origin: ProfileOrigin::UserConfig })
}

/// Reads and validates a profile file; the error names the file.
pub fn load_file(path: &Path) -> Result<HeadsetProfile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read the headset profile {}: {e}", path.display()))?;
    HeadsetProfile::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The profile found by [`locate`], read and validated, if there is one.
pub fn find(explicit: Option<&Path>) -> Result<Option<(Arc<HeadsetProfile>, Located)>, String> {
    match locate(explicit) {
        None => Ok(None),
        Some(located) => {
            let profile = load_file(&located.path).map_err(|e| format!("{e} (found through {})", located.origin))?;
            Ok(Some((Arc::new(profile), located)))
        }
    }
}

/// The profile found by [`locate`], read and validated; refuses with [`HOW_TO_SUPPLY`]
/// when there is none.
pub fn require(explicit: Option<&Path>) -> Result<(Arc<HeadsetProfile>, Located), String> {
    find(explicit)?.ok_or_else(|| HOW_TO_SUPPLY.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_file_wins() {
        let located = locate(Some(Path::new("/some/where.json"))).unwrap();
        assert_eq!(located.origin, ProfileOrigin::CommandLine);
        assert_eq!(located.path, Path::new("/some/where.json"));
    }

    #[test]
    fn a_missing_file_is_named_in_the_error() {
        let e = load_file(Path::new("/nonexistent/headset.profile.json")).unwrap_err();
        assert!(e.contains("/nonexistent/headset.profile.json"), "{e}");
    }

    #[test]
    fn the_refusal_says_how_to_supply_one() {
        for needle in ["--profile FILE", PROFILE_ENV, ".config/hmd/headset.profile.json"] {
            assert!(HOW_TO_SUPPLY.contains(needle), "{needle}");
        }
    }
}
