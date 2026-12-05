//! SVG documents: a document's TEXT (or bytes, from anywhere) turned,
//! through usvg's resolved tree, into a scene of the renderer's drawing primitives as plain data
//! ([`SvgScene`]), every element id addressable as a PART with a program-driven override
//! ([`DrawingSvgPart`], C# `DrawingSvgPart`) and bindable to tracks
//! ([`DrawingSvgShape::bind_part`]), and the document's OWN animations - time-based SMIL and a
//! subset of CSS `@keyframes` - evaluated for a time passed in into per-part overrides
//! ([`SvgAnimationFrame`]). [`DrawingSvgShape::draw_list`] walks it all into
//! [`SvgDrawCommand`]s. Nothing here reads a clock, a file or the network. As an element of a
//! drawing session ([`DrawingSession::draw_svg`](crate::DrawingSession::draw_svg)) the draw list
//! of the session's time is mapped command by command onto the renderer; `<text>` is laid out by
//! usvg with the fonts the application supplies ([`DrawingSvgOptions::fonts`]) and drawn as the
//! paths usvg makes of it.
//!
//! An `<image>` whose picture is itself an SVG document is drawn as that document's vector
//! content, placed by `preserveAspectRatio` and clipped to the element's box: a `data:` URL one
//! directly, and one that names a SEPARATE document (`href="badge.svg"`) when the application
//! supplies that document's text ([`DrawingSvgOptions::external_documents`],
//! [`SvgExternalDocuments`]; their own hrefs are looked up too, with cycles cut and the nesting
//! bounded). Raster pictures are drawn from the decoded pixels the application supplies.
//!
//! What is drawn, approximated, ignored and reported: [`DrawingSvg::report`]. The document's box
//! and what it draws: [`DrawingSvg::declares_size`], [`DrawingSvg::drawn_bounds`] and
//! [`DrawingSvg::natural_source`] (a size-less document shown by its drawing, the .NET
//! GameEngine's rule), fitted with [`DrawingSvgShape::source`] and clipped as a browser clips with
//! [`DrawingSvgShape::clip_to_document`].

pub(crate) mod animation;
mod drawing_svg;
mod drawing_svg_aspect;
mod drawing_svg_options;
mod drawing_svg_part;
mod drawing_svg_session;
mod drawing_svg_shape;
mod drawing_svg_warning;
mod scene_builder;
mod scene_walker;
mod svg_draw_command;
mod svg_drawn_bounds;
mod svg_element_tree;
mod svg_encode;
mod svg_external_documents;
mod svg_filter;
mod svg_group_node;
mod svg_leaf_nodes;
mod svg_paint;
mod svg_part_override;
mod svg_scene;
mod svg_stroke;

#[cfg(test)]
mod tests_scene;
#[cfg(test)]
mod tests_smil;
#[cfg(test)]
mod tests_css;
#[cfg(test)]
mod tests_draw;
#[cfg(test)]
mod tests_bounds;
#[cfg(test)]
mod tests_element_tree;
#[cfg(test)]
mod tests_external;

pub use animation::SvgAnimations;
pub use drawing_svg::{DrawingSvg, SYNTHETIC_ID_PREFIX};
pub use drawing_svg_aspect::DrawingSvgAspect;
pub use drawing_svg_options::DrawingSvgOptions;
pub use drawing_svg_part::DrawingSvgPart;
pub use drawing_svg_shape::DrawingSvgShape;
pub use drawing_svg_warning::{DrawingSvgWarning, DrawingSvgWarningKind};
pub use svg_external_documents::{SvgExternalDocuments, MAX_EXTERNAL_DEPTH, MAX_EXTERNAL_DOCUMENTS, MAX_EXTERNAL_LINKS, MAX_EXTERNAL_PARSES};
pub use svg_element_tree::{SvgElementKind, SvgElementNode, SvgElementTree, SvgHitClip, SvgHitClipShape, SvgHitMask, SvgHitShape, SvgPointerEvents};
pub use svg_draw_command::{SvgClipShape, SvgDrawCommand, SvgDrawList};
pub use svg_part_override::{SvgAnimationFrame, SvgPartOverride};
pub use svg_group_node::{SvgBlendMode, SvgClip, SvgGroupNode, SvgMask, SvgMaskKind};
pub use svg_leaf_nodes::{SvgImageNode, SvgImageSource, SvgPathNode};
pub use svg_paint::{SvgFill, SvgFillRule, SvgGradientStop, SvgLinearGradient, SvgPaint, SvgPattern, SvgRadialGradient, SvgSpread};
pub use svg_filter::{SvgCompositeOperator, SvgFilter, SvgFilterBlend, SvgFilterInput, SvgFilterKind, SvgFilterPrimitive, SvgLight, SvgTransferFunction, MAX_FILTER_SIDE};
pub use svg_scene::{SvgNodeKind, SvgPartBase, SvgPartInfo, SvgScene, SvgSceneNode};
pub use svg_stroke::{SvgLineCap, SvgLineJoin, SvgPaintOrder, SvgStroke};
