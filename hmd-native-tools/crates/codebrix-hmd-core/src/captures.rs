//! The captures folder: where the tools and the runtime write what they produce at run
//! time (recordings, controller report logs, saved calibrations, session logs, review
//! images, camera samples), and where the offscreen modes look for the stored headset
//! calibration and the `OWNER_TESTING` marker.
//!
//! It is decided when the program RUNS, never when it is compiled (a binary built in a
//! container must not write next to the source tree it was built from), in this order:
//!
//! 1. `$CODEBRIX_HMD_CAPTURES` ([`CAPTURES_ENV`]), if set and not empty (a relative path
//!    is taken relative to the current directory);
//! 2. `$XDG_DATA_HOME/codebrix-hmd/captures`, if `XDG_DATA_HOME` is an absolute path;
//! 3. `$HOME/.local/share/codebrix-hmd/captures`, if `HOME` is an absolute path;
//! 4. otherwise `codebrix-hmd/captures` in the system's temporary folder
//!    ([`std::env::temp_dir`]; with no usable home the files are at least written
//!    somewhere predictable).
//!
//! An empty `CODEBRIX_HMD_CAPTURES` counts as unset; an empty or relative
//! `XDG_DATA_HOME` or `HOME` counts as unusable (the XDG Base Directory specification
//! requires an absolute path).
//!
//! Command-line options that name a file or folder explicitly (for example
//! `--selftest-offscreen DIR`, `--offscreen DIR`, `hmd-tool replay DIR`) still win for
//! what they name. [`captures_dir`] is the one function every program uses; the folder
//! is created the first time it is asked for.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The environment variable that overrides the captures folder.
pub const CAPTURES_ENV: &str = "CODEBRIX_HMD_CAPTURES";

/// The folder under the per-user data folder (`$XDG_DATA_HOME` or `~/.local/share`).
pub const CAPTURES_SUBDIR: &str = "codebrix-hmd/captures";

/// The captures folder for the given values of `CODEBRIX_HMD_CAPTURES`, `XDG_DATA_HOME`
/// and `HOME` (rules 1 to 3 of the module documentation): `None` when none of them
/// gives one.
pub fn captures_dir_from(override_dir: Option<&OsStr>, xdg_data_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let absolute = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let data = absolute(xdg_data_home).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(data.join(CAPTURES_SUBDIR))
}

/// The process's captures folder, decided once.
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Decides this process's captures folder from the program instead of the environment
/// (an application that embeds the runtime and was told where its output goes). Only
/// before the folder is first used: afterwards it stays where it is and the folder in use
/// is returned as the error.
pub fn set_captures_dir(dir: PathBuf) -> Result<(), PathBuf> {
    let _ = std::fs::create_dir_all(&dir);
    DIR.set(dir).map_err(|_| captures_dir())
}

/// This process's captures folder (see the module documentation), created on first use.
///
/// Resolved once per process from the environment. Creating the folder is attempted once;
/// if it fails, the path is still returned and the first write into it reports the error.
pub fn captures_dir() -> PathBuf {
    DIR.get_or_init(|| {
        let dir = captures_dir_from(
            std::env::var_os(CAPTURES_ENV).as_deref(),
            std::env::var_os("XDG_DATA_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
        .unwrap_or_else(|| std::env::temp_dir().join(CAPTURES_SUBDIR));
        let _ = std::fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_then_xdg_data_home_then_home() {
        let s = |v: &'static str| Some(OsStr::new(v));
        assert_eq!(captures_dir_from(s("/x/caps"), s("/data"), s("/home/u")), Some(PathBuf::from("/x/caps")));
        assert_eq!(captures_dir_from(s("rel"), None, None), Some(PathBuf::from("rel")));
        assert_eq!(captures_dir_from(s(""), s("/data"), s("/home/u")), Some(PathBuf::from("/data/codebrix-hmd/captures")));
        assert_eq!(captures_dir_from(None, None, s("/home/u")), Some(PathBuf::from("/home/u/.local/share/codebrix-hmd/captures")));
        // XDG_DATA_HOME must be absolute (XDG Base Directory specification); so must HOME.
        assert_eq!(captures_dir_from(None, s("rel"), s("/home/u")), Some(PathBuf::from("/home/u/.local/share/codebrix-hmd/captures")));
        assert_eq!(captures_dir_from(None, s(""), s("rel")), None);
        assert_eq!(captures_dir_from(None, None, None), None);
    }
}
