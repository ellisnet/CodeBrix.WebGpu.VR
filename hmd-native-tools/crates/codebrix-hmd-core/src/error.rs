//! The error type shared by all headset drivers.

use std::fmt;
use std::io;

/// Result type used throughout the headset crates.
pub type HmdResult<T> = Result<T, HmdError>;

/// Something went wrong while talking to a headset.
#[derive(Debug)]
pub enum HmdError {
    /// No supported headset (or one of its parts) was found.
    NotFound(String),
    /// An operating-system level I/O error.
    Io(io::Error),
    /// The device did not answer in time.
    Timeout(String),
    /// The device answered with something the driver did not expect.
    Protocol(String),
    /// The factory calibration could not be decoded.
    Calibration(String),
    /// The operation is not possible in the driver's current state.
    InvalidState(String),
}

impl fmt::Display for HmdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HmdError::NotFound(what) => write!(f, "not found: {what}"),
            HmdError::Io(error) => write!(f, "I/O error: {error}"),
            HmdError::Timeout(what) => write!(f, "timed out: {what}"),
            HmdError::Protocol(what) => write!(f, "protocol error: {what}"),
            HmdError::Calibration(what) => write!(f, "calibration error: {what}"),
            HmdError::InvalidState(what) => write!(f, "invalid state: {what}"),
        }
    }
}

impl std::error::Error for HmdError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HmdError::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for HmdError {
    fn from(error: io::Error) -> Self {
        HmdError::Io(error)
    }
}
