//! [`glyph_outline`]: a glyph's outline as the font stores it, in font units with y UP
//! ([`GlyphOutline`]), read once per call by the font reader (unhinted).

use harfrust::font::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use harfrust::GlyphId;

use crate::text::font::Font;

/// One drawing command of an outline, in font units (y up). A contour starts with `MoveTo` and
/// ends with `Close`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineCommand {
    /// Starts a contour at a point.
    MoveTo {
        /// x, font units.
        x: f32,
        /// y, font units (up).
        y: f32,
    },
    /// A straight line to a point.
    LineTo {
        /// x, font units.
        x: f32,
        /// y, font units (up).
        y: f32,
    },
    /// A quadratic curve through one control point to a point.
    QuadTo {
        /// The control point's x.
        cx: f32,
        /// The control point's y.
        cy: f32,
        /// The end point's x.
        x: f32,
        /// The end point's y.
        y: f32,
    },
    /// A cubic curve through two control points to a point.
    CurveTo {
        /// The first control point's x.
        c0x: f32,
        /// The first control point's y.
        c0y: f32,
        /// The second control point's x.
        c1x: f32,
        /// The second control point's y.
        c1y: f32,
        /// The end point's x.
        x: f32,
        /// The end point's y.
        y: f32,
    },
    /// Closes the contour (a line back to its start, when it is not there).
    Close,
}

/// The box around every point of an outline (control points included), font units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutlineBounds {
    /// The smallest x.
    pub min_x: f32,
    /// The smallest y (the lowest point).
    pub min_y: f32,
    /// The largest x.
    pub max_x: f32,
    /// The largest y (the highest point).
    pub max_y: f32,
}

/// A glyph's outline in FONT UNITS (y up; the origin is the glyph's origin on the baseline), and
/// the box around its points. A glyph without ink (a space) has no commands and no bounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphOutline {
    /// The drawing commands, contour by contour.
    pub commands: Vec<OutlineCommand>,
    /// The box around every point (control points included); None when there is no ink.
    pub bounds: Option<OutlineBounds>,
}

impl GlyphOutline {
    /// The box around the points of a list of commands (control points included).
    pub fn bounds_of(commands: &[OutlineCommand]) -> Option<OutlineBounds> {
        let mut bounds: Option<OutlineBounds> = None;
        let mut add = |x: f32, y: f32| {
            let b = bounds.get_or_insert(OutlineBounds { min_x: x, min_y: y, max_x: x, max_y: y });
            b.min_x = b.min_x.min(x);
            b.min_y = b.min_y.min(y);
            b.max_x = b.max_x.max(x);
            b.max_y = b.max_y.max(y);
        };
        for command in commands {
            match *command {
                OutlineCommand::MoveTo { x, y } | OutlineCommand::LineTo { x, y } => add(x, y),
                OutlineCommand::QuadTo { cx, cy, x, y } => {
                    add(cx, cy);
                    add(x, y);
                }
                OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y } => {
                    add(c0x, c0y);
                    add(c1x, c1y);
                    add(x, y);
                }
                OutlineCommand::Close => {}
            }
        }
        bounds
    }

    /// An outline from commands, with its bounds worked out.
    pub fn from_commands(commands: Vec<OutlineCommand>) -> GlyphOutline {
        let bounds = GlyphOutline::bounds_of(&commands);
        GlyphOutline { commands, bounds }
    }
}

/// The font reader's path sink into commands.
struct Sink(Vec<OutlineCommand>);

impl PathSink for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(OutlineCommand::MoveTo { x, y });
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(OutlineCommand::LineTo { x, y });
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.push(OutlineCommand::QuadTo { cx, cy, x, y });
    }

    fn curve_to(&mut self, c0x: f32, c0y: f32, c1x: f32, c1y: f32, x: f32, y: f32) {
        self.0.push(OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y });
    }

    fn close(&mut self) {
        self.0.push(OutlineCommand::Close);
    }
}

/// The outline of glyph `glyph_id` of `font`, in font units (y up), unhinted. A glyph the font
/// does not hold, a glyph without ink and a glyph the reader cannot draw give an empty outline.
/// Glyph 0 is the font's `.notdef` glyph (a box in many fonts; nothing in some).
pub fn glyph_outline(font: &Font, glyph_id: u32) -> GlyphOutline {
    let mut sink = Sink(Vec::new());
    if glyph_id < font.glyph_count() {
        if let Some(glyph) = font.face().outline_glyphs().get(GlyphId::new(glyph_id)) {
            if glyph.draw(&DrawOptions::new(), DrawMemory::Scratch, &mut sink).is_err() {
                sink.0.clear();
            }
        }
    }
    GlyphOutline::from_commands(sink.0)
}
