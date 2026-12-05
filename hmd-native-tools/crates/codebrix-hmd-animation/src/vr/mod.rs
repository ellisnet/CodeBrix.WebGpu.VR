//! THE VR SIDE of the crate: what a VR session uses to show 2D drawings on panels in the world.
//!
//! - [`DrawingDescription`] and the types under it ([`description`]): a drawing as PLAIN DATA
//!   (`Send + Sync`), the form in which the managed side's `CodeBrix.WebGpu.VR.Animation` contract
//!   crosses (a binary "CBDS" blob read into these types by [`cbds::read`]).
//! - [`Drawing`]: the retained drawing made from a description, replaced whole on each commit,
//!   with a clock advanced natively ([`DrawingTime`]: fixed, or a playback controller), rendered
//!   into a texture of the panel's size by [`OffscreenRenderer`](crate::rendering::OffscreenRenderer)
//!   only in frames where its description, its time or the size changed; cue events; element
//!   bounds; safe-area checks; exports.
//! - [`FontSet`]: fonts as bytes, shareable between threads; each thread makes its own registry.
//! - [`services`]: the synchronous measuring and layout calls.
//!
//! A drawing is rendered ONCE per frame (mono) into its panel's texture; the panel is drawn in
//! both eyes by the session. The drawing itself lives on the render thread.

pub mod cbds;
pub mod description;
mod build;
mod drawing;
mod fonts;
pub mod services;
#[cfg(test)]
mod tests;

pub use description::{DrawingDescription, DrawingResources, ElementDescription, ElementKind, LayerDescription};
pub use drawing::{Drawing, DrawingEvent, DrawingTime};
pub use fonts::{FontEntry, FontSet};
