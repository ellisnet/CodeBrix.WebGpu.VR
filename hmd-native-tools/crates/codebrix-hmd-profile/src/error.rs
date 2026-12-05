//! Why a profile was refused.

use std::fmt;

/// The class of a [`ProfileError`]: what kind of mistake the profile holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProfileErrorKind {
    /// The text is not JSON, or its top level is not an object.
    NotJson,
    /// A required field is missing.
    Missing,
    /// A field holds the wrong kind of JSON value (a string where a number belongs, ...).
    WrongType,
    /// A number lies outside the allowed range, or a list is too short or too long.
    OutOfRange,
    /// A value is of the right type and range but not acceptable (a malformed identifier,
    /// a duplicate, fields that contradict each other).
    Invalid,
    /// A procedure name that is not in this schema's vocabulary.
    UnknownProcedure,
    /// A name from a closed vocabulary (other than a procedure) that is not in it.
    UnknownValue,
    /// The protocol family is not one this library implements.
    UnsupportedFamily,
    /// The profile is written for a newer schema version than this library reads.
    SchemaTooNew,
    /// The profile's schema version is older than any this library reads.
    SchemaTooOld,
}

impl ProfileErrorKind {
    /// A short name of the class, for messages and tests.
    pub fn name(self) -> &'static str {
        match self {
            Self::NotJson => "not JSON",
            Self::Missing => "missing field",
            Self::WrongType => "wrong type",
            Self::OutOfRange => "out of range",
            Self::Invalid => "invalid value",
            Self::UnknownProcedure => "unknown procedure",
            Self::UnknownValue => "unknown value",
            Self::UnsupportedFamily => "unsupported protocol family",
            Self::SchemaTooNew => "schema too new",
            Self::SchemaTooOld => "schema too old",
        }
    }
}

/// A profile the loader refused: where (the JSON path of the offending field, for example
/// `cameras.controllerFrames.cycle[1]`; empty for the document as a whole), the class of
/// mistake and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileError {
    /// The JSON path of the field, `.` between object keys and `[i]` for list entries.
    pub path: String,
    /// The class of mistake.
    pub kind: ProfileErrorKind,
    /// What is wrong, in words.
    pub message: String,
}

impl ProfileError {
    pub(crate) fn new(path: &str, kind: ProfileErrorKind, message: impl Into<String>) -> Self {
        Self { path: path.to_string(), kind, message: message.into() }
    }
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            write!(f, "headset profile: {} ({})", self.message, self.kind.name())
        } else {
            write!(f, "headset profile, at \"{}\": {} ({})", self.path, self.message, self.kind.name())
        }
    }
}

impl std::error::Error for ProfileError {}

/// The result of the loader's steps.
pub type ProfileResult<T> = Result<T, ProfileError>;
