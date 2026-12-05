//! The SYNCHRONOUS services the managed side calls (C#'s measuring and geometry, answered by the
//! engine that draws, so the numbers agree with the picture): text measuring and layout with a
//! drawing's fonts, missing characters, and path geometry. They run on the CALLING thread (the
//! session's command thread), with that thread's registry of the font set ([`FontSet::registry`]).
//!
//! Path geometry needs no function here: a [`PathGeometry`](crate::paths::PathGeometry) is plain
//! data (`Send`) and answers measuring, points and tangents along it, trims, combining (union,
//! intersection, difference, exclusive-or), outlines of strokes, inflating, containment, distances
//! and nearest points itself - the C# `PathGeometry` calls map onto its methods one to one.
//! Element bounds, outlines and safe-area checks need the drawing at its time:
//! [`Drawing::element_bounds`](crate::vr::Drawing::element_bounds),
//! [`Drawing::check_safe_area`](crate::vr::Drawing::check_safe_area).

use std::rc::Rc;

use crate::shapes::{TextShape, TextShapeOptions};
use crate::text::{MeasureTextOptions, MissingCharacter, TextLayoutEngine, TextLayoutOptions, TextLayoutResult, TextRunDescriptor, TextShapingMode};
use crate::vr::fonts::FontSet;

/// The advance width of one line of text at `size` (drawing units), as it is drawn (C#
/// `FontRegistry.MeasureText`). The error says what is missing (no font, an unknown family).
pub fn measure_text(fonts: &FontSet, text: &str, size: f32, options: &MeasureTextOptions) -> Result<f32, String> {
    fonts.registry().measure_text(text, size, options)
}

/// The characters of `text` that the family lacks (C# `FontRegistry.GetMissingCharacters`).
pub fn missing_characters(fonts: &FontSet, text: &str, family_name: Option<&str>) -> Result<Vec<MissingCharacter>, String> {
    fonts.registry().get_missing_characters(text, family_name)
}

/// A paragraph laid out (C# `DrawingSession.LayoutText` / `TextLayoutEngine.Layout`): lines,
/// clusters, metrics and bounds, exactly as a text block element draws it.
pub fn layout_text(fonts: &FontSet, text: &str, size: f32, family_name: Option<&str>, options: Option<&TextLayoutOptions>) -> Result<Rc<TextLayoutResult>, String> {
    TextLayoutEngine::layout(&fonts.registry(), text, size, family_name, options)
}

/// Runs of differently styled text laid out as one paragraph (C# `LayoutTextRuns`).
pub fn layout_text_runs(fonts: &FontSet, runs: &[TextRunDescriptor], options: Option<&TextLayoutOptions>) -> Result<Rc<TextLayoutResult>, String> {
    TextLayoutEngine::layout_runs(&fonts.registry(), runs, options)
}

/// [`measure_text`] with the shaping mode chosen (C# `FontRegistry.MeasureText(..., shaping)`):
/// the width a line made with that mode has.
pub fn measure_text_with_shaping(fonts: &FontSet, text: &str, size: f32, options: &MeasureTextOptions, shaping: TextShapingMode) -> Result<f32, String> {
    fonts.registry().measure_text_with_shaping(text, size, options, shaping)
}

/// [`layout_text`] with the shaping mode chosen (C# `TextLayoutOptions.Shaping`).
pub fn layout_text_with_shaping(fonts: &FontSet, text: &str, size: f32, family_name: Option<&str>, options: Option<&TextLayoutOptions>, shaping: TextShapingMode) -> Result<Rc<TextLayoutResult>, String> {
    TextLayoutEngine::layout_with_shaping(&fonts.registry(), text, size, family_name, options, shaping)
}

/// [`layout_text_runs`] with the shaping mode chosen (C# `TextLayoutOptions.Shaping`).
pub fn layout_text_runs_with_shaping(fonts: &FontSet, runs: &[TextRunDescriptor], options: Option<&TextLayoutOptions>, shaping: TextShapingMode) -> Result<Rc<TextLayoutResult>, String> {
    TextLayoutEngine::layout_runs_with_shaping(&fonts.registry(), runs, options, shaping)
}

/// One line of text shaped as a text element draws it (C# `new TextShape(...)` for its width,
/// clusters and missing characters), with the shaping mode chosen, at the origin.
pub fn shape_text_line(fonts: &FontSet, text: &str, size: f32, options: TextShapeOptions, shaping: TextShapingMode) -> Result<TextShape, String> {
    TextShape::new_with_shaping(text, 0.0, 0.0, size, &fonts.registry(), options, shaping)
}
