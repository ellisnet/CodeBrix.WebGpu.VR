//! Text: fonts from BYTES, shaping, glyph outlines, coverage rasterising, a glyph atlas,
//! measuring, paragraphs and pictures of text - the native text of the VR runtime. What the
//! application measures through these functions is what is drawn: the managed side asks the
//! native side synchronously (the C interface's `cbhmd_font_*` and `cbhmd_text_*` functions,
//! codebrix-hmd) instead of shaping with an engine of its own.
//!
//! WHO DRAWS WITH IT: the session layer (codebrix-hmd-session) makes panel text and the
//! library's own lettering (the activation plate, the menu, the loading display) in the
//! application's font with [`render_paragraph`]; the 3D scene's sprite canvases
//! (codebrix-hmd-graphics) do the same; the 2D drawings' renderer (codebrix-hmd-animation), which
//! lays its text out with a text engine of its own, rasterises those glyph outlines with
//! [`rasterize_outline`] and packs them into glyph atlases ([`GlyphAtlas::insert_bitmap`]).
//!
//! FONTS FROM BYTES ONLY. A [`Font`] is made from the bytes of a TrueType or OpenType file that
//! the application hands over (read by the managed side from its own assets). Fonts are
//! process-wide objects shared by every thread. There is no path, no system font and NO FALLBACK
//! FONT: a character the font lacks is drawn as the font's own `.notdef` glyph (glyph 0) and is
//! REPORTED ([`MissingCharacter`]), never looked up in another font.
//!
//! SEPARATE FUNCTIONS, one per step, each usable on its own:
//! - [`Font::from_bytes`], [`Font::metrics`], [`Font::glyph_for_char`],
//!   [`Font::missing_characters`] - reading the font file (no shaping, no rasterising);
//! - [`shape_text`] - one line shaped through harfrust (kerning, ligatures, contextual forms,
//!   marks) into positioned glyphs ([`ShapedText`]);
//! - [`measure_text`] - the width of every line and the vertical metrics ([`TextMetrics`]);
//! - [`glyph_outline`] - a glyph's outline in font units ([`GlyphOutline`]);
//! - [`rasterize_glyph`] / [`rasterize_outline`] - an outline turned into coverage, one byte a
//!   pixel ([`GlyphBitmap`]), by ab_glyph_rasterizer;
//! - [`GlyphAtlas`] - an incremental glyph atlas with a pixel buffer the CALLER uploads, and
//!   [`GlyphAtlas::layout_text`], the call a renderer that draws text as textured quads makes:
//!   "this string at this size" becomes a list of [`GlyphQuad`]s (an atlas rectangle and where to
//!   put it) and the metrics ([`TextQuads`]);
//! - [`layout_paragraph`] - a PARAGRAPH: the text wrapped within a width (at spaces, measured
//!   with the font's real shaping; `\n` still breaks; a word wider than the box broken inside
//!   itself as a last resort; optionally between any two characters), each line aligned
//!   ([`TextAlign`]), an optional limit of lines or height with what was cut ([`Paragraph`]:
//!   every glyph with its glyph id and EXACT pen position, for drawing outlines);
//!   [`fit_paragraph`] - the largest size at which a whole text fits a box; and
//!   [`GlyphAtlas::paragraph_quads`] - the same paragraph as atlas quads ([`TextQuads`]);
//! - [`GlyphAtlas::create_texture`] and [`GlyphAtlas::upload_to`] - optional helpers that make a
//!   `wgpu` texture of the atlas and write the changed part into it;
//! - [`render_paragraph`] - a paragraph drawn into an RGBA picture ([`TextImage`]): what a text
//!   texture or a text panel shows.
//!
//! Nothing here needs a GPU except the two upload helpers, so the whole facility is tested on the
//! host. Apart from [`render_paragraph`] (one colour, on the CPU) nothing here draws: colour,
//! alpha, rotation and scale are the caller's (a sprite batch drawing the quads with a tint, for
//! example), and so is alignment, except in a paragraph.
//!
//! UNITS. Sizes are the em size in PIXELS (the pixels of the picture or atlas the text is drawn
//! into; a panel then gives those pixels a size in metres). Positions are pixels, x to the right and y DOWN,
//! from the text's ORIGIN: the start of the first line's pen, ON ITS BASELINE. Outlines are in the
//! font's own units, y UP, as the font stores them.
//!
//! THE SUBPIXEL POLICY. [`GlyphAtlas::layout_text`] puts every glyph's bitmap on WHOLE pixels of
//! the text's own grid: each line's baseline is rounded to a whole pixel, and each glyph's pen
//! position is rounded to a whole pixel (the default, [`GlyphAtlasOptions::subpixel_positions`]
//! 1) or to the nearest of 2, 3 or 4 horizontal steps, each step rasterised as a glyph of its own
//! (sharper spacing in small text, more atlas entries). Vertical positions are never subpixel.
//! So text is crisp when its origin lands on a whole pixel and it is drawn at the size it was laid
//! out at, unscaled and unrotated; a scaled or rotated quad is filtered by the sampler (lay out at
//! the size you draw at, and use linear filtering for turned text).
//!
//! THE SIZE KEY. The atlas keeps each glyph once per (font, glyph, size, subpixel step); sizes are
//! taken to the nearest 1/64 pixel. Each new size adds a full set of glyphs: draw text that grows
//! or shrinks over time at one size and scale its quads, rather than laying it out at every size.
//!
//! WHAT IS NOT HERE: hyphenation and justified text (a paragraph wraps at spaces or, if asked,
//! between characters, and aligns left, right or centred; [`GlyphAtlas::layout_text`] and
//! [`measure_text`] break only at `\n`), the Unicode bidirectional algorithm (a line is shaped as
//! one run in the direction of its first strong character; MIXED DIRECTIONS ON ONE LINE ARE NOT
//! REORDERED, in a paragraph too), vertical text, hinting (outlines are
//! unhinted), colour and bitmap glyphs (emoji draw as their outline glyph, if any).
//!
//! FONT VARIATIONS: a variable font is used at its default instance unless it is made AT A
//! LOCATION of its design space ([`Font::from_collection_with_variations`]); then shaping, the
//! advances, the outlines (so the rasterised glyphs) and the vertical metrics are all that
//! instance's. One location per font: make another font for another weight.

mod atlas;
mod atlas_upload;
mod font;
mod layout;
mod measure;
mod outline;
mod packer;
mod paragraph;
mod raster;
mod shaping;
mod text_image;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_atlas;
#[cfg(test)]
mod tests_variations;

pub use atlas::{AtlasError, AtlasGlyph, AtlasPixelFormat, AtlasRect, GlyphAtlas, GlyphAtlasOptions};
pub use font::{Font, FontAxis, FontMetrics, FontVariation, MissingCharacter};
pub use layout::{GlyphQuad, TextLine, TextQuads};
pub use measure::{measure_text, TextMetrics};
pub use outline::{glyph_outline, GlyphOutline, OutlineBounds, OutlineCommand};
pub use paragraph::{fit_paragraph, layout_paragraph, LineEnd, Paragraph, ParagraphFit, ParagraphGlyph, ParagraphLine, ParagraphOptions, TextAlign};
pub use raster::{rasterize_glyph, rasterize_outline, GlyphBitmap, MAX_RASTER_SIZE};
pub use shaping::{shape_text, ShapedGlyph, ShapedText, ShapingOptions};
pub use text_image::{render_paragraph, TextImage, TextImageOptions};
