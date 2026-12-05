//! [`GraphicsError`]: why a model, a texture, a ground or another scene resource could not be
//! made, or why a call named something that does not exist.

use std::fmt;

/// Why something could not be done. The message says what is wrong and, where it can, what to
/// do about it (a damaged model blob names the record and field that is wrong).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphicsError {
    message: String,
}

impl GraphicsError {
    /// An error with this message.
    pub fn new(message: impl Into<String>) -> GraphicsError {
        GraphicsError { message: message.into() }
    }

    /// The message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for GraphicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GraphicsError {}
