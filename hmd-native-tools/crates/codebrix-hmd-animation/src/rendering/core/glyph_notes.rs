//! WHAT LIES UNDER A COVERAGE-TEXT RUN (Not in C#; CoverageBackground::Auto). In a frame that has
//! coverage text - and only then: a frame without it does none of this work - the builder notes
//! the device box of every draw it makes, per GROUP LEVEL (the layer's target, and each offscreen
//! group's own target on top of it), and marks the draws that are SOLID FILLS at least 90 %
//! opaque: their colour, the part of them the rectangular clips around them show, and - for a fill
//! that is not a rectangle - the scene's elements and transform of its path.
//!
//! For a run's device box T, from the run's level down to the layer's own (an offscreen group's
//! content lies over what was drawn before the group began), newest first:
//!   1. the topmost noted SOLID FILL that CONTAINS T decides: its colour. A rectangle's containment
//!      is exact; another shape contains T when T lies inside its box and its clip and the shape
//!      (its fill rule, its curves) holds T's four corners and its centre (a concave shape could
//!      still dip into T between them: an approximation). Draws that only cross T - strokes, lines,
//!      other text, markers, fills that do not contain T - are passed over: they neither decide
//!      nor stop the search.
//!   2. With no containing fill, but SOMETHING drawn in the layer under T: in-layer content of no
//!      one known colour (`Under::Something`).
//!   3. Nothing drawn in the layer under T: the layer's backdrop (`Under::Nothing`).
//!
//! THE GRID AND THE BOUND: per level a uniform grid of 64-pixel cells lists, per cell, every draw
//! that touches it and, apart, the solid fills. A lookup reads the solid fills of ONE cell of T
//! (a fill containing T touches every cell T touches) and the draws of T's cells, newest first;
//! each list is read for at most [`SCAN_LIMIT`] entries - beyond that (a cell holding tens of
//! thousands of markers over the background) the answer is `Something` (the in-layer estimate).
//! Every noted draw is kept for the frame (nothing is forgotten); the grids and lists keep their
//! storage from frame to frame.

use std::ops::Range;

use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};

/// The grid's cell, device pixels.
const CELL: f64 = 64.0;

/// The most entries a lookup reads of one list (see the module's text).
pub(crate) const SCAN_LIMIT: usize = 2048;

/// What a solid fill is, for the containment test: its colour (sRGB-encoded), the box of the part
/// the rectangular clips show, and for a shape that is not a rectangle its path in the scene
/// (elements, transform, even-odd).
#[derive(Clone, Debug)]
pub(crate) struct Solid {
    pub(crate) color: [f32; 3],
    pub(crate) shown: Rect,
    pub(crate) path: Option<(Range<u32>, Affine, bool)>,
}

/// One noted draw: its device box, and what it is when it is a solid fill.
#[derive(Clone, Debug)]
struct Entry {
    rect: Rect,
    solid: Option<Solid>,
}

/// The draws of one group level, and the grids of the cells they touch.
#[derive(Default)]
struct Level {
    entries: Vec<Entry>,
    cells: Vec<Vec<u32>>,
    solids: Vec<Vec<u32>>,
}

/// What lies under a run's box in the layer (see the module's text).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Under {
    /// A solid fill of this colour (sRGB-encoded) contains the run.
    Fill([f32; 3]),
    /// Something drawn in the layer under the run, of no one known colour.
    Something,
    /// Nothing drawn in the layer under the run: the layer's backdrop.
    Nothing,
}

/// The notes of one frame (see the module's text).
#[derive(Default)]
pub(crate) struct BackdropNotes {
    levels: Vec<Level>,
    depth: usize,
    active: bool,
    cols: usize,
    rows: usize,
    /// The solid fill the draw being made is (set just before it; taken by `note`).
    pub(crate) pending: Option<Solid>,
}

impl BackdropNotes {
    /// A new frame of `width` x `height` device pixels; `active` false (a frame without coverage
    /// text) makes every call a no-op.
    pub(crate) fn begin(&mut self, active: bool, width: u32, height: u32) {
        self.active = active;
        self.pending = None;
        self.depth = 0;
        if !active {
            return;
        }
        let (cols, rows) = (((width as f64) / CELL).ceil().max(1.0) as usize, ((height as f64) / CELL).ceil().max(1.0) as usize);
        if (cols, rows) != (self.cols, self.rows) {
            self.levels.clear();
            self.cols = cols;
            self.rows = rows;
        }
        if self.levels.is_empty() {
            self.levels.push(Level::default());
        }
        self.clear_level(0);
    }

    fn clear_level(&mut self, depth: usize) {
        let cells = self.cols * self.rows;
        let level = &mut self.levels[depth];
        level.entries.clear();
        for grid in [&mut level.cells, &mut level.solids] {
            grid.resize_with(cells, Vec::new);
            for c in grid.iter_mut() {
                c.clear();
            }
        }
    }

    /// An offscreen group begins: its draws go to a level of their own.
    pub(crate) fn push_level(&mut self) {
        if !self.active {
            return;
        }
        self.depth += 1;
        if self.levels.len() <= self.depth {
            self.levels.push(Level::default());
        }
        self.clear_level(self.depth);
    }

    /// The group ends (its composite is then noted on the level below, as any draw).
    pub(crate) fn pop_level(&mut self) {
        if self.active && self.depth > 0 {
            self.depth -= 1;
        }
    }

    /// Notes a draw's device box on the current level (a solid fill when `pending` says so).
    pub(crate) fn note(&mut self, rect: Rect) {
        if !self.active {
            return;
        }
        let solid = self.pending.take();
        // A rectangle's own box is exact (the draw's box is grown by a pixel for its edge).
        let rect = match &solid {
            Some(s) if s.path.is_none() => s.shown,
            _ => rect,
        };
        if !(rect.width() > 0.0 && rect.height() > 0.0) {
            return;
        }
        let (cols, rows) = (self.cols, self.rows);
        let level = &mut self.levels[self.depth];
        let index = level.entries.len() as u32;
        let is_solid = solid.is_some();
        level.entries.push(Entry { rect, solid });
        let (c0, c1, r0, r1) = cell_span(rect, cols, rows);
        for row in r0..=r1 {
            for col in c0..=c1 {
                level.cells[row * cols + col].push(index);
                if is_solid {
                    level.solids[row * cols + col].push(index);
                }
            }
        }
    }

    /// What lies under a run's device box (see the module's text); `elements` are the scene's
    /// path elements (the solid fills' paths index them).
    pub(crate) fn under(&self, t: Rect, elements: &[PathEl]) -> Under {
        if !self.active || !(t.width() > 0.0 && t.height() > 0.0) {
            return Under::Nothing;
        }
        let (c0, c1, r0, r1) = cell_span(t, self.cols, self.rows);
        let mut met = false;
        for depth in (0..=self.depth).rev() {
            let level = &self.levels[depth];
            // 1. The topmost solid fill containing T: in the solid list of T's first cell.
            let list = &level.solids[r0 * self.cols + c0];
            for &i in list.iter().rev().take(SCAN_LIMIT) {
                let e = &level.entries[i as usize];
                if let Some(s) = &e.solid {
                    if contains(s, &e.rect, t, elements) {
                        return Under::Fill(s.color);
                    }
                }
            }
            if list.len() > SCAN_LIMIT {
                met = true;
            }
            // 2. Anything of this level under T at all.
            if !met {
                'cells: for row in r0..=r1 {
                    for col in c0..=c1 {
                        let cell = &level.cells[row * self.cols + col];
                        if cell.len() > SCAN_LIMIT || cell.iter().rev().any(|&i| overlaps(&level.entries[i as usize].rect, &t)) {
                            met = true;
                            break 'cells;
                        }
                    }
                }
            }
        }
        if met {
            Under::Something
        } else {
            Under::Nothing
        }
    }
}

/// True when a solid fill contains the box `t` (see the module's text).
fn contains(s: &Solid, rect: &Rect, t: Rect, elements: &[PathEl]) -> bool {
    if !rect.contains_rect(t) || !s.shown.contains_rect(t) {
        return false;
    }
    let Some((range, transform, even_odd)) = &s.path else {
        return true;
    };
    let det = transform.determinant();
    if det.is_nan() || det.abs() <= 1e-12 {
        return false;
    }
    let inverse = transform.inverse();
    let (start, end) = (range.start as usize, range.end as usize);
    if end > elements.len() || start >= end {
        return false;
    }
    let path = BezPath::from_vec(elements[start..end].to_vec());
    let points = [Point::new(t.x0, t.y0), Point::new(t.x1, t.y0), Point::new(t.x1, t.y1), Point::new(t.x0, t.y1), t.center()];
    points.iter().all(|p| {
        let w = path.winding(inverse * *p);
        if *even_odd {
            w % 2 != 0
        } else {
            w != 0
        }
    })
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// The cells a box touches (columns and rows, inclusive), within the grid.
fn cell_span(r: Rect, cols: usize, rows: usize) -> (usize, usize, usize, usize) {
    let c = |v: f64, n: usize| ((v / CELL).floor().max(0.0) as usize).min(n - 1);
    (c(r.x0, cols), c(r.x1, cols), c(r.y0, rows), c(r.y1, rows))
}
