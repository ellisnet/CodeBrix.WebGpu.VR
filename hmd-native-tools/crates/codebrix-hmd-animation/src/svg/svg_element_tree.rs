//! [`SvgElementTree`]: a loaded document's ELEMENTS as the C# library the VR contract mirrors
//! compiles them into its scene - one node per compiled element, what it became (its
//! [`SvgElementKind`]), its id, its tag name, the link of an anchor (`href`, `target`, `title`),
//! its own and accumulated transforms, its bounds in its own coordinates and in the document's,
//! and whether it is visible and paints anything. This is what C#'s `DrawingSvgScene` /
//! `DrawingSvgNode` answer (hit boxes, link regions, tooltips over the drawn picture).
//!
//! It is NOT the drawing's scene ([`SvgScene`](crate::svg::SvgScene)): usvg resolves a document
//! into groups and paths for drawing (anchors, `use` and `switch` gone, text turned into paths,
//! groups added for transforms), which loses what the managed tree must report. So this tree is
//! built from the document's XML by the managed library's compile rules, and takes from the
//! drawing's scene only what needs a layout engine or a decoder: a text element's box and an
//! embedded picture's pixel size.
//!
//! THE RULES (those of the mirrored library's scene compiler, `SvgSceneCompiler`):
//!
//! * The root `svg` and a nested `svg` are FRAGMENTS: transform = their `transform` then the
//!   viewBox mapping into x, y, width, height (`preserveAspectRatio`); their geometry starts as
//!   that viewport rectangle and grows by their children's. `g` is a GROUP, `a` an ANCHOR, `switch`
//!   a SWITCH (only its first child whose conditions pass is compiled). Their children are every
//!   element child; their geometry is the union of the children's geometry through each child's
//!   own transform (children that are `display: none`, or have no area, add nothing).
//! * `use` is a USE: transform = its `transform` then a move by x, y (not for a symbol); its one
//!   child is the element it names, compiled under it (a `symbol` as a FRAGMENT with its viewBox
//!   mapped into x, y, width, height). A missing or recursive reference: no child, not renderable.
//! * `path` is a PATH; `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon` are SHAPES: the
//!   geometry is the outline's tight box in the element's own coordinates (no stroke; a box with no
//!   width or no height is EMPTY). A path or shape with markers gets one MARKER node per marker
//!   drawn (start, every mid vertex, end), placed and turned as the marker asks, holding the
//!   marker's first drawable child.
//! * `image` is an IMAGE: renderable with a box only when its picture can be had - an embedded
//!   `data:` picture, or an SVG document (a `data:` URL, or a separate document whose text the
//!   application supplied, as the mirrored library loads it from its file): its box is the picture's
//!   size placed in the element's box by `preserveAspectRatio` (for a document, its own size), except
//!   a separate document whose root states no size (width and height 100% or absent), which takes
//!   the element's whole box unless `preserveAspectRatio` is none. Any other external href (a raster
//!   file, a document not supplied, one cut as a cycle) is not renderable and has no box.
//! * `text` (and its `tspan`s, which are not nodes of their own) is a TEXT node whose box is the
//!   text's box as laid out with the document's fonts.
//! * Every other element (`defs`, `title`, `desc`, `style`, `metadata`, gradients, `clipPath`,
//!   `pattern`, `filter` ...) is a CONTAINER - `mask` a MASK, `marker` a MARKER, `symbol` a
//!   FRAGMENT - with no children, no box and nothing renderable. Elements in other namespaces are
//!   not compiled.
//! * Visible: `visibility` (inherited; `hidden` and `collapse` hide) and `display` (not
//!   inherited; `none` hides) by attribute, style attribute or the document's style sheet; an
//!   anchor is always visible. Renderable: a visible element that is displayed (a fragment, an
//!   anchor and a marker always).
//!
//! The text's box comes from usvg's layout (rustybuzz with the supplied fonts) - the layout the
//! text is DRAWN with: SVG's text box (the advances, kerning included; the fonts' ascent and
//! descent), made a whole number of units wide as the mirrored library's measuring makes it. Its
//! top and bottom are the mirrored library's to the thousandth of a unit for the test documents.
//! WIDTHS - THE ONE KNOWN DIFFERENCE, and why the native value stands: the mirrored library
//! measures each PIECE of a text (the characters between two element boundaries, e.g. the text
//! before, inside and after a `tspan`) on its own - shaped without the pieces around it, so no
//! kerning across a piece boundary, and each piece's width rounded up to a whole unit
//! (CodeBrix.Imaging's `TextMeasurer.GetSize` ends in `MathF.Ceiling`) - and lays the rounded
//! pieces end to end. By the font's own metrics the exact advance sum with kerning is the text's
//! width (SVG and CSS shape across element boundaries where the style does not change), and it is
//! what the native renderer draws, so the native box follows the drawing and rounds up once. For a
//! text of ONE piece the two agree (whole-unit widths alike); for a text of n pieces the mirrored
//! library's box is wider by up to n - 1 units of rounding plus the kerning lost at each boundary
//! (Roboto 20 px: up to about 1.5 units a pair, e.g. AV, VA, AT, TA); with `text-anchor` middle
//! or end the box moves by half or all of that. Measured on test_files/text_widths (see
//! tests_element_tree): one piece and most splits equal, five pieces +1 unit, a split at four
//! kerning pairs +6 units.

use std::collections::{HashMap, HashSet};

use kurbo::{Affine, BezPath, Rect, Shape};
use usvg::roxmltree;

use crate::svg::animation::css_animation::StyleSheet;

/// What an element became (C#'s `DrawingSvgNodeKind`; the numbers are its values).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SvgElementKind {
    /// Not classified further.
    Unknown = 0,
    /// The root `svg`, a nested `svg`, or a `symbol` (directly, or instanced by a `use`).
    Fragment = 1,
    /// A `g`.
    Group = 2,
    /// An `a` (a hyperlink).
    Anchor = 3,
    /// A `use`.
    Use = 4,
    /// A `switch`.
    Switch = 5,
    /// An `image`.
    Image = 6,
    /// A `text`.
    Text = 7,
    /// A `marker` (as an element, or one drawn on a path's vertex).
    Marker = 8,
    /// A `path`.
    Path = 9,
    /// A basic shape: `circle`, `ellipse`, `rect`, `line`, `polyline` or `polygon`.
    Shape = 10,
    /// A `mask`.
    Mask = 11,
    /// Any other element.
    Container = 12,
}

/// One node of the tree (see the module's text for every field's rule).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgElementNode {
    /// What the element became.
    pub kind: SvgElementKind,
    /// The element's `id`; None when it has none.
    pub id: Option<String>,
    /// The element's tag name; None for an element the mirrored library knows no name for
    /// (`style`).
    pub element_name: Option<String>,
    /// An anchor's link (`href`, else `xlink:href`); None for every other kind.
    pub href: Option<String>,
    /// An anchor's `target`; None for every other kind.
    pub target: Option<String>,
    /// An anchor's `xlink:title`; None for every other kind.
    pub title: Option<String>,
    /// The parent's index (None for the root).
    pub parent: Option<usize>,
    /// The children's indices, in document order.
    pub children: Vec<usize>,
    /// The node's own geometry in its own coordinates (before its transform); None when empty.
    pub geometry_bounds: Option<Rect>,
    /// The area it occupies in the document's coordinates (its geometry through its total
    /// transform, an axis-aligned box); None when empty.
    pub document_bounds: Option<Rect>,
    /// The transform the element contributes, relative to its parent.
    pub transform: Affine,
    /// The transform from the document root down to the node.
    pub total_transform: Affine,
    /// `visibility` is not hidden and `display` is not `none`.
    pub visible: bool,
    /// `display` is not `none` (a node that is not displayed hides its whole subtree from hit
    /// tests; a hidden one only itself).
    pub displayed: bool,
    /// The element paints something of its own.
    pub renderable: bool,
    /// A path's or shape's outline in its own coordinates and whether it fills even-odd (None for
    /// every other kind): what a point is hit-tested against.
    pub outline: Option<(BezPath, bool)>,
    /// The element has a fill a point can hit (its `fill`, inherited, is not `none`).
    pub fill_hit: bool,
    /// The element has a stroke a point can hit (its `stroke`, inherited, is not `none` and its
    /// width is above 0).
    pub stroke_hit: bool,
    /// Its stroke's width (`stroke-width`, inherited; 1 by default).
    pub stroke_width: f64,
    /// Which parts of it a point may hit (`pointer-events`, inherited; `visiblePainted` by
    /// default).
    pub pointer_events: SvgPointerEvents,
    /// The clips a point must be inside to reach the node or anything under it (its
    /// `clip-path`, the clip path's own `clip-path`, an image's viewport), in the node's OWN
    /// coordinates (a document point mapped through the inverse of its total transform). All must
    /// hold; empty: nothing clips.
    pub clips: Vec<SvgHitClip>,
    /// Its `mask` as a hit test sees it: a point reaches the node or anything under it only where
    /// the mask's content paints (None: no mask).
    pub mask: Option<SvgHitMask>,
}

/// The `pointer-events` property (which parts of a node a point may hit; SVG 1.1's values).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SvgPointerEvents {
    /// Fill or stroke where painted, when visible (the default).
    #[default]
    VisiblePainted = 0,
    /// The fill area, painted or not, when visible.
    VisibleFill = 1,
    /// The stroke area, painted or not, when visible.
    VisibleStroke = 2,
    /// Fill or stroke area, painted or not, when visible.
    Visible = 3,
    /// Fill or stroke where painted, visible or not.
    Painted = 4,
    /// The fill area, visible or not.
    Fill = 5,
    /// The stroke area, visible or not.
    Stroke = 6,
    /// Fill or stroke area, painted or not, visible or not.
    All = 7,
    /// Never hit.
    None = 8,
}

impl SvgPointerEvents {
    /// The value of a `pointer-events` property (None: not one of SVG's values).
    pub fn parse(value: &str) -> Option<SvgPointerEvents> {
        Some(match value.trim() {
            "visiblePainted" | "auto" => SvgPointerEvents::VisiblePainted,
            "visibleFill" => SvgPointerEvents::VisibleFill,
            "visibleStroke" => SvgPointerEvents::VisibleStroke,
            "visible" => SvgPointerEvents::Visible,
            "painted" => SvgPointerEvents::Painted,
            "fill" => SvgPointerEvents::Fill,
            "stroke" => SvgPointerEvents::Stroke,
            "all" => SvgPointerEvents::All,
            "none" => SvgPointerEvents::None,
            _ => return None,
        })
    }
}

/// One clip of a hit test: a point is inside when it is inside ANY of its shapes (their union;
/// no shapes: nothing is inside). Geometry is in the clipped node's own coordinates.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SvgHitClip {
    /// The shapes.
    pub shapes: Vec<SvgHitClipShape>,
}

/// One shape of a clip: inside by its `clip-rule`, and inside every clip of its own (a clip
/// path child's own `clip-path`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgHitClipShape {
    /// The outline, in the clipped node's own coordinates.
    pub path: BezPath,
    /// `clip-rule: evenodd`.
    pub even_odd: bool,
    /// The shape's own clips (all must hold).
    pub clips: Vec<SvgHitClip>,
}

/// A mask as a hit test sees it: a point is inside when it lies in the mask's rectangle AND
/// hits the fill or the stroke of something the mask's content paints (pointer-events of the
/// content do not matter). Geometry is in the masked node's own coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgHitMask {
    /// The mask's rectangle (x, y, width, height by its `maskUnits`); None: an empty mask (an
    /// object-bounding-box mask on a node with no area) that hides everything.
    pub rect: Option<Rect>,
    /// The content's painted shapes.
    pub shapes: Vec<SvgHitShape>,
}

/// One painted shape of a mask's content.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgHitShape {
    /// The outline (a text's or an image's box as a rectangle), in the masked node's own
    /// coordinates.
    pub path: BezPath,
    /// `fill-rule: evenodd`.
    pub even_odd: bool,
    /// Its fill is painted.
    pub fill: bool,
    /// Its stroke is painted.
    pub stroke: bool,
    /// The stroke's width, the masked node's units (the shape's width times its scale).
    pub stroke_width: f64,
}

/// Whether `p` is inside `path` by the rule (winding number; even-odd: odd windings).
pub(crate) fn inside(path: &BezPath, even_odd: bool, p: kurbo::Point) -> bool {
    let w = path.winding(p);
    if even_odd { w % 2 != 0 } else { w != 0 }
}

/// The distance from `p` to the outline of `path` (every segment, closing segments included).
pub(crate) fn distance_to_outline(path: &BezPath, p: kurbo::Point) -> f64 {
    use kurbo::ParamCurveNearest;
    let mut best = f64::INFINITY;
    for seg in path.segments() {
        best = best.min(seg.nearest(p, 1e-6).distance_sq);
    }
    // A subpath of one point (a move only) is a point.
    if best.is_infinite() {
        for el in path.elements() {
            if let kurbo::PathEl::MoveTo(q) = el {
                best = best.min((*q - p).hypot2());
            }
        }
    }
    best.sqrt()
}

impl SvgHitClip {
    /// Whether `p` (the clipped node's own coordinates) is inside.
    pub fn contains(&self, p: kurbo::Point) -> bool {
        self.shapes.iter().any(|s| inside(&s.path, s.even_odd, p) && s.clips.iter().all(|c| c.contains(p)))
    }
}

impl SvgHitShape {
    /// Whether `p` hits its painted fill or stroke.
    pub fn hits(&self, p: kurbo::Point) -> bool {
        (self.fill && inside(&self.path, self.even_odd, p)) || (self.stroke && self.stroke_width > 0.0 && distance_to_outline(&self.path, p) <= self.stroke_width / 2.0)
    }
}

impl SvgHitMask {
    /// Whether `p` (the masked node's own coordinates) is where the mask's content paints.
    pub fn contains(&self, p: kurbo::Point) -> bool {
        self.rect.is_some_and(|r| p.x >= r.x0 && p.x < r.x1 && p.y >= r.y0 && p.y < r.y1) && self.shapes.iter().any(|s| s.hits(p))
    }
}

/// The element tree of a document: nodes in traversal order (parents before children, document
/// order), the root first.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SvgElementTree {
    nodes: Vec<SvgElementNode>,
}

impl SvgElementTree {
    /// Every node, parents before children, in document order (index 0 is the root).
    pub fn nodes(&self) -> &[SvgElementNode] {
        &self.nodes
    }

    /// The root (None only for an empty tree).
    pub fn root(&self) -> Option<&SvgElementNode> {
        self.nodes.first()
    }

    /// The first node (in traversal order) compiled from an element with this id.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id.as_deref() == Some(id))
    }

    /// Every node a document point hits, a node's children before the node, in document order
    /// (the mirrored library's `HitTest(point)`; C#'s `DrawingSvgScene.HitTest` follows the same
    /// rules over the node records): see [`SvgElementTree::hits`].
    pub fn hit_test(&self, point: kurbo::Point) -> Vec<usize> {
        let mut out = Vec::new();
        if !self.nodes.is_empty() {
            self.collect(0, point, &mut out);
        }
        out
    }

    /// The topmost node a document point hits (what a click there lands on): the last child
    /// first, then the node (the mirrored library's `HitTestTopmostNode`).
    pub fn hit_test_topmost(&self, point: kurbo::Point) -> Option<usize> {
        if self.nodes.is_empty() { None } else { self.topmost(0, point) }
    }

    /// Whether a point may reach node `i` or anything under it: inside its document box, then -
    /// mapped into the node's own coordinates - inside every clip and where its mask paints.
    pub fn can_hit(&self, i: usize, point: kurbo::Point) -> bool {
        let n = &self.nodes[i];
        let Some(b) = n.document_bounds else { return false };
        if !(point.x >= b.x0 && point.x < b.x1 && point.y >= b.y0 && point.y < b.y1) {
            return false;
        }
        if n.clips.is_empty() && n.mask.is_none() {
            return true;
        }
        if n.total_transform.determinant().abs() < 1e-12 {
            return false;
        }
        let local = n.total_transform.inverse() * point;
        n.clips.iter().all(|c| c.contains(local)) && n.mask.as_ref().is_none_or(|m| m.contains(local))
    }

    /// Whether node `i` ITSELF is hit at a document point (its children aside): renderable,
    /// reachable ([`can_hit`](SvgElementTree::can_hit)), and by its `pointer-events` - a path or
    /// shape inside its fill (by its fill rule) or within half its stroke's width of its outline,
    /// exactly; a text or an image anywhere in its box; containers never by themselves.
    pub fn hits(&self, i: usize, point: kurbo::Point) -> bool {
        let n = &self.nodes[i];
        if !n.renderable || !self.can_hit(i, point) {
            return false;
        }
        use SvgPointerEvents as P;
        let (needs_visible, fill_area, stroke_area, painted_only) = match n.pointer_events {
            P::None => return false,
            P::VisiblePainted => (true, true, true, true),
            P::VisibleFill => (true, true, false, false),
            P::VisibleStroke => (true, false, true, false),
            P::Visible => (true, true, true, false),
            P::Painted => (false, true, true, true),
            P::Fill => (false, true, false, false),
            P::Stroke => (false, false, true, false),
            P::All => (false, true, true, false),
        };
        if needs_visible && !n.visible {
            return false;
        }
        match n.kind {
            SvgElementKind::Path | SvgElementKind::Shape => {
                let Some((path, even_odd)) = &n.outline else { return false };
                let local = if n.total_transform.determinant().abs() < 1e-12 { return false } else { n.total_transform.inverse() * point };
                let fill = fill_area && (!painted_only || n.fill_hit) && inside(path, *even_odd, local);
                // The stroke's area: half its width either side (no stroke painted: none wide).
                let width = if n.stroke_hit { n.stroke_width } else { 0.0 };
                fill || (stroke_area && (!painted_only || n.stroke_hit) && distance_to_outline(path, local) <= width / 2.0)
            }
            SvgElementKind::Text | SvgElementKind::Image => fill_area,
            _ => false,
        }
    }

    fn collect(&self, i: usize, point: kurbo::Point, out: &mut Vec<usize>) {
        if !self.nodes[i].displayed || !self.can_hit(i, point) {
            return;
        }
        for &c in &self.nodes[i].children {
            self.collect(c, point, out);
        }
        if self.hits(i, point) {
            out.push(i);
        }
    }

    fn topmost(&self, i: usize, point: kurbo::Point) -> Option<usize> {
        if !self.nodes[i].displayed || !self.can_hit(i, point) {
            return None;
        }
        for &c in self.nodes[i].children.iter().rev() {
            if let Some(hit) = self.topmost(c, point) {
                return Some(hit);
            }
        }
        self.hits(i, point).then_some(i)
    }
}

/// What the builder needs from the drawing's scene for a leaf it cannot measure itself.
pub(crate) enum LeafFacts {
    /// A text element's box in its own coordinates (None: nothing laid out).
    Text(Option<Rect>),
    /// An image's picture: its pixel size when it is embedded and its header could be read.
    Image(Option<(f64, f64)>),
    /// An image whose picture is a separate SVG document of no stated size: its box is the
    /// element's whole box (the nested document's viewport), as the mirrored library compiles it.
    /// (A sized or `data:` URL document is reported as [`LeafFacts::Image`] with its own size.)
    NestedDocument,
}

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// Builds the tree of `doc` (the document as the application wrote it). `leaf` answers for
/// `text` and `image` elements; `sheet` is the document's style sheet; `dpi` sizes physical
/// units.
pub(crate) fn build(doc: &roxmltree::Document, sheet: &StyleSheet, dpi: f64, leaf: &dyn Fn(roxmltree::Node) -> Option<LeafFacts>) -> SvgElementTree {
    let root = doc.root_element();
    let ids: HashMap<&str, roxmltree::Node> = doc.descendants().filter(|n| n.is_element()).filter_map(|n| n.attribute("id").map(|i| (i, n))).collect::<Vec<_>>().into_iter().rev().collect();
    let view_box = root.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok());
    let mut b = Builder { nodes: Vec::new(), sheet, dpi, ids, leaf, viewport: (100.0, 100.0), active_refs: HashSet::new() };
    // Percentages and the root's size are taken against the root's viewBox (else its size).
    let (w, h) = (b.length_of(root, "width", Axis::X, None), b.length_of(root, "height", Axis::Y, None));
    b.viewport = match view_box {
        Some(v) if v.w > 0.0 && v.h > 0.0 => (v.w, v.h),
        _ => (w.unwrap_or(100.0), h.unwrap_or(100.0)),
    };
    b.compile(root, None, Affine::IDENTITY, false);
    SvgElementTree { nodes: b.nodes }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Other,
}

struct Builder<'a, 'd> {
    nodes: Vec<SvgElementNode>,
    sheet: &'a StyleSheet,
    dpi: f64,
    ids: HashMap<&'d str, roxmltree::Node<'d, 'd>>,
    leaf: &'a dyn Fn(roxmltree::Node) -> Option<LeafFacts>,
    viewport: (f64, f64),
    /// The elements a `use` or a marker is being compiled through (a reference back into one of
    /// them is a cycle: not compiled again).
    active_refs: HashSet<roxmltree::NodeId>,
}

/// The axis-aligned box of `r` through `m` (None stays None).
fn map_rect(m: Affine, r: Option<Rect>) -> Option<Rect> {
    let r = r?;
    let points = [m * kurbo::Point::new(r.x0, r.y0), m * kurbo::Point::new(r.x1, r.y0), m * kurbo::Point::new(r.x0, r.y1), m * kurbo::Point::new(r.x1, r.y1)];
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    non_empty(Rect::new(x0, y0, x1, y1))
}

/// A box with no width or no height is empty (Skia's rule).
fn non_empty(r: Rect) -> Option<Rect> {
    (r.width() > 0.0 && r.height() > 0.0 && r.x0.is_finite() && r.y0.is_finite() && r.x1.is_finite() && r.y1.is_finite()).then_some(r)
}

fn parse_transform(e: roxmltree::Node) -> Affine {
    e.attribute("transform").and_then(|t| t.parse::<svgtypes::Transform>().ok()).map(|t| Affine::new([t.a, t.b, t.c, t.d, t.e, t.f])).unwrap_or(Affine::IDENTITY)
}

/// The viewBox mapping of `view_box` into the rectangle x, y, w, h by `preserveAspectRatio`.
fn view_box_transform(view_box: Option<svgtypes::ViewBox>, aspect: Option<&str>, x: f64, y: f64, w: f64, h: f64) -> Affine {
    let Some(vb) = view_box.filter(|v| v.w > 0.0 && v.h > 0.0) else {
        return Affine::translate((x, y));
    };
    let aspect = aspect.and_then(|a| a.parse::<svgtypes::AspectRatio>().ok()).unwrap_or_default();
    let (mut sx, mut sy) = (w / vb.w, h / vb.h);
    if aspect.align != svgtypes::Align::None {
        let s = if aspect.slice { sx.max(sy) } else { sx.min(sy) };
        sx = s;
        sy = s;
    }
    let (fx, fy) = match aspect.align {
        svgtypes::Align::None | svgtypes::Align::XMinYMin => (0.0, 0.0),
        svgtypes::Align::XMidYMin => (0.5, 0.0),
        svgtypes::Align::XMaxYMin => (1.0, 0.0),
        svgtypes::Align::XMinYMid => (0.0, 0.5),
        svgtypes::Align::XMidYMid => (0.5, 0.5),
        svgtypes::Align::XMaxYMid => (1.0, 0.5),
        svgtypes::Align::XMinYMax => (0.0, 1.0),
        svgtypes::Align::XMidYMax => (0.5, 1.0),
        svgtypes::Align::XMaxYMax => (1.0, 1.0),
    };
    let (tx, ty) = (x + (w - vb.w * sx) * fx - vb.x * sx, y + (h - vb.h * sy) * fy - vb.y * sy);
    Affine::new([sx, 0.0, 0.0, sy, tx, ty])
}

/// Where a picture of `src` (width, height) lands in the box `dest` by `preserveAspectRatio`.
fn placed_picture(src: (f64, f64), dest: Rect, aspect: Option<&str>) -> Rect {
    let m = view_box_transform(Some(svgtypes::ViewBox { x: 0.0, y: 0.0, w: src.0, h: src.1 }), aspect, dest.x0, dest.y0, dest.width(), dest.height());
    m.transform_rect_bbox(Rect::new(0.0, 0.0, src.0, src.1))
}

/// The first box of `boxes` that is not empty unioned with every later one.
fn union_of(start: Option<Rect>, more: impl Iterator<Item = Option<Rect>>) -> Option<Rect> {
    let mut bounds = start;
    for r in more.flatten() {
        bounds = Some(match bounds {
            Some(b) => b.union(r),
            None => r,
        });
    }
    bounds
}

impl<'a, 'd> Builder<'a, 'd> {
    fn length(&self, value: &str, axis: Axis, font_size: f64) -> Option<f64> {
        let l = value.parse::<svgtypes::Length>().ok()?;
        let n = l.number;
        Some(match l.unit {
            svgtypes::LengthUnit::None | svgtypes::LengthUnit::Px => n,
            svgtypes::LengthUnit::Em => n * font_size,
            svgtypes::LengthUnit::Ex => n * font_size / 2.0,
            svgtypes::LengthUnit::In => n * self.dpi,
            svgtypes::LengthUnit::Cm => n * self.dpi / 2.54,
            svgtypes::LengthUnit::Mm => n * self.dpi / 25.4,
            svgtypes::LengthUnit::Pt => n * self.dpi / 72.0,
            svgtypes::LengthUnit::Pc => n * self.dpi / 6.0,
            svgtypes::LengthUnit::Percent => {
                let (w, h) = self.viewport;
                let base = match axis {
                    Axis::X => w,
                    Axis::Y => h,
                    Axis::Other => ((w * w + h * h) / 2.0).sqrt(),
                };
                n * base / 100.0
            }
        })
    }

    /// A length attribute of `e` (None when missing or unreadable; `fallback` then).
    fn length_of(&self, e: roxmltree::Node, name: &str, axis: Axis, fallback: Option<f64>) -> Option<f64> {
        e.attribute(name).and_then(|v| self.length(v, axis, 16.0)).or(fallback)
    }

    fn num(&self, e: roxmltree::Node, name: &str, axis: Axis) -> f64 {
        self.length_of(e, name, axis, Some(0.0)).unwrap_or(0.0)
    }

    /// A presentation property by the cascade: the attribute, the style sheet, the style attribute.
    fn property(&self, e: roxmltree::Node, name: &str) -> Option<String> {
        self.sheet.static_property(e, name).map(|v| v.trim().to_string())
    }

    /// An inherited property: the nearest element (this one or an ancestor) that sets it.
    fn inherited(&self, e: roxmltree::Node, name: &str) -> Option<String> {
        e.ancestors().filter(|a| a.is_element()).find_map(|a| self.property(a, name).filter(|v| !v.eq_ignore_ascii_case("inherit")))
    }

    fn display_none(&self, e: roxmltree::Node) -> bool {
        self.property(e, "display").is_some_and(|d| d.eq_ignore_ascii_case("none"))
    }

    /// `visibility`, inherited: the nearest element (this one or an ancestor) that sets it.
    fn visibility_visible(&self, e: roxmltree::Node) -> bool {
        for a in e.ancestors().filter(|a| a.is_element()) {
            if let Some(v) = self.property(a, "visibility").filter(|v| !v.eq_ignore_ascii_case("inherit")) {
                return !(v.eq_ignore_ascii_case("hidden") || v.eq_ignore_ascii_case("collapse"));
            }
        }
        true
    }

    /// The conditional processing attributes pass (`requiredExtensions` names nothing this
    /// engine has; `systemLanguage` is matched against English; `requiredFeatures` is ignored as
    /// SVG 2 ignores it).
    fn has_features(&self, e: roxmltree::Node) -> bool {
        if e.attribute("requiredExtensions").is_some_and(|v| !v.trim().is_empty()) {
            return false;
        }
        if let Some(langs) = e.attribute("systemLanguage") {
            return langs.split(',').map(str::trim).any(|l| l.eq_ignore_ascii_case("en") || l.to_ascii_lowercase().starts_with("en-"));
        }
        true
    }

    fn reference(&self, e: roxmltree::Node, names: &[&str]) -> Option<roxmltree::Node<'d, 'd>> {
        let href = names.iter().find_map(|n| e.attribute(*n)).or_else(|| e.attribute((XLINK_NS, "href")))?;
        let id = href.trim().strip_prefix('#')?;
        self.ids.get(id).copied()
    }

    fn push(&mut self, mut node: SvgElementNode, parent: Option<usize>) -> usize {
        node.parent = parent;
        self.nodes.push(node);
        let i = self.nodes.len() - 1;
        if let Some(p) = parent {
            self.nodes[p].children.push(i);
        }
        i
    }

    fn node(e: roxmltree::Node, kind: SvgElementKind, transform: Affine, parent_total: Affine) -> SvgElementNode {
        let name = e.tag_name().name();
        SvgElementNode {
            kind,
            id: e.attribute("id").map(str::to_string),
            element_name: (name != "style").then(|| name.to_string()),
            href: None,
            target: None,
            title: None,
            parent: None,
            children: Vec::new(),
            geometry_bounds: None,
            document_bounds: None,
            transform,
            total_transform: parent_total * transform,
            visible: true,
            displayed: true,
            renderable: false,
            outline: None,
            fill_hit: false,
            stroke_hit: false,
            stroke_width: 1.0,
            pointer_events: SvgPointerEvents::VisiblePainted,
            clips: Vec::new(),
            mask: None,
        }
    }

    /// The union of a structural node's children's geometry through their own transforms
    /// (children that are `display: none` add nothing), from `start`; then its document box.
    fn finish_bounds(&mut self, i: usize, start: Option<Rect>, displayed: &[bool]) {
        let children = self.nodes[i].children.clone();
        let boxes: Vec<Option<Rect>> = children.iter().zip(displayed.iter().copied().chain(std::iter::repeat(true))).map(|(c, shown)| if shown { map_rect(self.nodes[*c].transform, self.nodes[*c].geometry_bounds) } else { None }).collect();
        let bounds = union_of(start, boxes.into_iter());
        self.nodes[i].geometry_bounds = bounds;
        self.nodes[i].document_bounds = map_rect(self.nodes[i].total_transform, bounds);
    }

    /// Compiles `e` under `parent`; returns the node's index and whether it is displayed (None:
    /// not compiled). `markers_off`: inside a marker (its content's own markers are not drawn).
    fn compile(&mut self, e: roxmltree::Node<'d, 'd>, parent: Option<usize>, parent_total: Affine, in_marker: bool) -> Option<(usize, bool)> {
        if !e.is_element() || e.tag_name().namespace() != Some(SVG_NS) {
            return None;
        }
        let name = e.tag_name().name();
        let visible = self.visibility_visible(e);
        let displayed = !self.display_none(e);
        let features = self.has_features(e);
        let i = match name {
            "svg" => {
                let own = parse_transform(e);
                let is_root = parent.is_none();
                let (x, y) = if is_root { (0.0, 0.0) } else { (self.num(e, "x", Axis::X), self.num(e, "y", Axis::Y)) };
                let view_box = e.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok());
                let w = self.length_of(e, "width", Axis::X, None).unwrap_or(if is_root { self.viewport.0 } else { self.viewport.0 });
                let h = self.length_of(e, "height", Axis::Y, None).unwrap_or(if is_root { self.viewport.1 } else { self.viewport.1 });
                let fragment = (w > 0.0 && h > 0.0).then(|| Rect::new(x, y, x + w, y + h));
                let transform = if features { own * view_box_transform(view_box, e.attribute("preserveAspectRatio"), x, y, w, h) } else { Affine::IDENTITY };
                let mut n = Builder::node(e, SvgElementKind::Fragment, transform, parent_total);
                n.visible = visible && displayed;
                n.renderable = features;
                let i = self.push(n, parent);
                if features {
                    let total = self.nodes[i].total_transform;
                    let shown = self.children(e, i, total, in_marker);
                    self.finish_bounds(i, fragment, &shown);
                }
                i
            }
            "g" | "a" => {
                let kind = if name == "a" { SvgElementKind::Anchor } else { SvgElementKind::Group };
                let mut n = Builder::node(e, kind, parse_transform(e), parent_total);
                if kind == SvgElementKind::Anchor {
                    n.href = e.attribute("href").or_else(|| e.attribute((XLINK_NS, "href"))).map(str::to_string);
                    n.target = e.attribute("target").map(str::to_string);
                    n.title = e.attribute((XLINK_NS, "title")).map(str::to_string);
                    n.visible = true;
                    n.renderable = true;
                } else {
                    n.visible = visible && displayed;
                    n.renderable = features && visible && displayed;
                }
                let i = self.push(n, parent);
                let total = self.nodes[i].total_transform;
                let shown = self.children(e, i, total, in_marker);
                self.finish_bounds(i, None, &shown);
                i
            }
            "switch" => {
                let mut n = Builder::node(e, SvgElementKind::Switch, parse_transform(e), parent_total);
                n.visible = visible && displayed;
                n.renderable = features && visible && displayed;
                let i = self.push(n, parent);
                let total = self.nodes[i].total_transform;
                let active = e.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(SVG_NS)).find(|c| self.has_features(*c));
                let mut shown = Vec::new();
                if let Some(c) = active
                    && let Some((_, s)) = self.compile(c, Some(i), total, in_marker)
                {
                    shown.push(s);
                }
                self.finish_bounds(i, None, &shown);
                i
            }
            "use" => self.compile_use(e, parent, parent_total, visible, displayed, features, in_marker),
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
                let kind = if name == "path" { SvgElementKind::Path } else { SvgElementKind::Shape };
                let path = self.outline(e);
                let mut n = Builder::node(e, kind, parse_transform(e), parent_total);
                n.geometry_bounds = path.as_ref().and_then(|p| non_empty(p.bounding_box()));
                n.document_bounds = map_rect(n.total_transform, n.geometry_bounds);
                n.visible = visible && displayed;
                n.renderable = features && visible && displayed;
                let fill = self.inherited(e, "fill").unwrap_or_else(|| "black".to_string());
                let stroke = self.inherited(e, "stroke").unwrap_or_else(|| "none".to_string());
                n.stroke_width = self.inherited(e, "stroke-width").and_then(|v| self.length(&v, Axis::Other, 16.0)).unwrap_or(1.0);
                n.fill_hit = !fill.eq_ignore_ascii_case("none");
                n.stroke_hit = !stroke.eq_ignore_ascii_case("none") && n.stroke_width > 0.0;
                let even_odd = self.inherited(e, "fill-rule").is_some_and(|r| r.eq_ignore_ascii_case("evenodd"));
                n.outline = path.clone().map(|p| (p, even_odd));
                let i = self.push(n, parent);
                if !in_marker && let Some(p) = path {
                    self.markers(e, i, &p, parent_total);
                }
                i
            }
            "image" => {
                let mut n = Builder::node(e, SvgElementKind::Image, parse_transform(e), parent_total);
                n.visible = visible && displayed;
                let (x, y, w, h) = (self.num(e, "x", Axis::X), self.num(e, "y", Axis::Y), self.num(e, "width", Axis::X), self.num(e, "height", Axis::Y));
                let facts = (self.leaf)(e);
                let nested = matches!(facts, Some(LeafFacts::NestedDocument));
                let picture = match facts {
                    Some(LeafFacts::Image(size)) => size,
                    Some(LeafFacts::NestedDocument) => Some((w, h)),
                    _ => None,
                };
                n.renderable = features && visible && displayed && w > 0.0 && h > 0.0 && picture.is_some_and(|(pw, ph)| pw > 0.0 && ph > 0.0);
                if n.renderable {
                    let dest = Rect::new(x, y, x + w, y + h);
                    let placed = if nested { dest } else { placed_picture(picture.unwrap_or((1.0, 1.0)), dest, e.attribute("preserveAspectRatio")) };
                    n.geometry_bounds = non_empty(placed);
                    n.document_bounds = map_rect(n.total_transform, n.geometry_bounds);
                }
                self.push(n, parent)
            }
            "text" => {
                let mut n = Builder::node(e, SvgElementKind::Text, parse_transform(e), parent_total);
                n.visible = visible && displayed;
                n.renderable = features && visible && displayed;
                n.geometry_bounds = match (self.leaf)(e) {
                    Some(LeafFacts::Text(r)) => r.and_then(non_empty).map(|r| self.whole_width(e, r)),
                    _ => None,
                };
                n.document_bounds = map_rect(n.total_transform, n.geometry_bounds);
                self.push(n, parent)
            }
            // A marker is compiled only where a path or shape draws it.
            "marker" => return None,
            _ => {
                let kind = match name {
                    "mask" => SvgElementKind::Mask,
                    "symbol" => SvgElementKind::Fragment,
                    "marker" => SvgElementKind::Marker,
                    _ => SvgElementKind::Container,
                };
                // Of these, the drawable kinds of the mirrored library carry their transform.
                let transform = if matches!(name, "symbol" | "marker" | "foreignObject") { parse_transform(e) } else { Affine::IDENTITY };
                let mut n = Builder::node(e, kind, transform, parent_total);
                if matches!(name, "symbol" | "marker" | "foreignObject") {
                    n.visible = visible && displayed;
                }
                self.push(n, parent)
            }
        };
        if name != "a" {
            self.nodes[i].displayed = displayed;
        }
        self.hit_regions(e, i);
        Some((i, displayed))
    }

    /// The hit-test facts of node `i` compiled from `e`: its `pointer-events`, its clips (its
    /// `clip-path`; an image's viewport) and its mask, mapped into its own coordinates with its
    /// geometry box as the object bounding box.
    fn hit_regions(&mut self, e: roxmltree::Node<'d, 'd>, i: usize) {
        self.nodes[i].pointer_events = self.inherited(e, "pointer-events").and_then(|v| SvgPointerEvents::parse(&v)).unwrap_or_default();
        let bbox = self.nodes[i].geometry_bounds;
        let mut clips = Vec::new();
        if e.tag_name().name() == "image" && self.nodes[i].renderable {
            // An image is clipped to its viewport (x, y, width, height).
            let (x, y, w, h) = (self.num(e, "x", Axis::X), self.num(e, "y", Axis::Y), self.num(e, "width", Axis::X), self.num(e, "height", Axis::Y));
            clips.push(SvgHitClip { shapes: vec![SvgHitClipShape { path: Rect::new(x, y, x + w, y + h).to_path(0.1), even_odd: false, clips: Vec::new() }] });
        }
        if let Some(cp) = self.url_reference(e, "clip-path", "clipPath") {
            let mut visited = HashSet::new();
            clips.extend(self.clip_path(cp, bbox, Affine::IDENTITY, &mut visited));
        }
        self.nodes[i].clips = clips;
        if let Some(m) = self.url_reference(e, "mask", "mask") {
            self.nodes[i].mask = Some(self.mask_coverage(m, bbox));
        }
    }

    /// The element a `url(#id)` property of `e` names, when it is a `tag` element.
    fn url_reference(&self, e: roxmltree::Node, name: &str, tag: &str) -> Option<roxmltree::Node<'d, 'd>> {
        let v = self.property(e, name)?;
        let id = v.trim().strip_prefix("url(")?.strip_suffix(')')?.trim().trim_matches(|c| c == '\'' || c == '"').strip_prefix('#')?.to_string();
        self.ids.get(id.as_str()).copied().filter(|n| n.tag_name().name() == tag && n.tag_name().namespace() == Some(SVG_NS))
    }

    /// The units mapping of an object-bounding-box space (None: the box is empty).
    fn bbox_units(bbox: Option<Rect>) -> Option<Affine> {
        let b = bbox.filter(|b| b.width() > 0.0 && b.height() > 0.0)?;
        Some(Affine::translate((b.x0, b.y0)) * Affine::scale_non_uniform(b.width(), b.height()))
    }

    /// The clips of a `clipPath` (the mirrored library's clip compiler): its own `clip-path`
    /// first (a referenced clip path, intersected), then the union of its children - shapes,
    /// paths, `use`s of them and texts (by their box) - each through its own transform, inside
    /// its own `clip-path`, by `clip-rule` (the child's, else the clip path's); all under the clip
    /// path's `transform` and, for `clipPathUnits="objectBoundingBox"`, the box. `outer` maps the
    /// clip path's space into the clipped node's.
    fn clip_path(&self, cp: roxmltree::Node<'d, 'd>, bbox: Option<Rect>, outer: Affine, visited: &mut HashSet<roxmltree::NodeId>) -> Vec<SvgHitClip> {
        if !visited.insert(cp.id()) {
            return Vec::new();
        }
        let units = if cp.attribute("clipPathUnits").map(str::trim) == Some("objectBoundingBox") { Builder::bbox_units(bbox) } else { Some(Affine::IDENTITY) };
        let Some(units) = units else {
            // An object-bounding-box clip on a node without area: nothing is inside.
            visited.remove(&cp.id());
            return vec![SvgHitClip::default()];
        };
        let space = outer * parse_transform(cp) * units;
        let mut out = Vec::new();
        // Its own clip-path, in the clip path's space (the mirrored library maps the point through
        // the clip path's transform before testing the referenced one).
        if let Some(inner) = self.url_reference(cp, "clip-path", "clipPath") {
            out.extend(self.clip_path(inner, bbox, space, visited));
        }
        let rule = self.property(cp, "clip-rule");
        let mut shapes = Vec::new();
        for c in cp.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(SVG_NS)) {
            if self.display_none(c) || !self.visibility_visible(c) {
                continue;
            }
            self.clip_child(c, space, rule.as_deref(), bbox, visited, &mut shapes);
        }
        visited.remove(&cp.id());
        // A clip path without geometry of its own clips by its referenced clip path alone (when it
        // has one; with neither, nothing is inside).
        if !shapes.is_empty() || out.is_empty() {
            out.push(SvgHitClip { shapes });
        }
        out
    }

    fn clip_child(&self, c: roxmltree::Node<'d, 'd>, space: Affine, parent_rule: Option<&str>, bbox: Option<Rect>, visited: &mut HashSet<roxmltree::NodeId>, shapes: &mut Vec<SvgHitClipShape>) {
        let name = c.tag_name().name();
        let own = space * parse_transform(c);
        let even_odd = self.property(c, "clip-rule").as_deref().or(parent_rule).is_some_and(|r| r.trim().eq_ignore_ascii_case("evenodd"));
        let (path, local_box) = match name {
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => match self.outline(c) {
                Some(p) => {
                    let b = non_empty(p.bounding_box());
                    (p, b)
                }
                None => return,
            },
            "text" => match (self.leaf)(c) {
                Some(LeafFacts::Text(Some(r))) => (r.to_path(0.1), Some(r)),
                _ => return,
            },
            "use" => {
                let Some(t) = self.reference(c, &["href"]).filter(|t| !visited.contains(&t.id())) else { return };
                let moved = own * Affine::translate((self.num(c, "x", Axis::X), self.num(c, "y", Axis::Y)));
                if matches!(t.tag_name().name(), "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text") {
                    visited.insert(c.id());
                    self.clip_child(t, moved, parent_rule, bbox, visited, shapes);
                    visited.remove(&c.id());
                }
                return;
            }
            _ => return,
        };
        // The child's own clip-path is in the child's coordinates, its box the child's outline's.
        let clips = match self.url_reference(c, "clip-path", "clipPath") {
            Some(inner) => self.clip_path(inner, local_box, own, visited),
            None => Vec::new(),
        };
        shapes.push(SvgHitClipShape { path: own * path, even_odd, clips });
    }

    /// A `mask` as a hit test sees it (the mirrored library's mask node: its rectangle by
    /// `maskUnits` - object bounding box by default, -10 % / 120 % - and its content by
    /// `maskContentUnits`), in the masked node's own coordinates.
    fn mask_coverage(&self, m: roxmltree::Node<'d, 'd>, bbox: Option<Rect>) -> SvgHitMask {
        let user_space = m.attribute("maskUnits").map(str::trim) == Some("userSpaceOnUse");
        let rect = if user_space {
            let (x, y) = (self.length_of(m, "x", Axis::X, None).unwrap_or(-0.1 * self.viewport.0), self.length_of(m, "y", Axis::Y, None).unwrap_or(-0.1 * self.viewport.1));
            let (w, h) = (self.length_of(m, "width", Axis::X, None).unwrap_or(1.2 * self.viewport.0), self.length_of(m, "height", Axis::Y, None).unwrap_or(1.2 * self.viewport.1));
            non_empty(Rect::new(x, y, x + w, y + h))
        } else {
            Builder::bbox_units(bbox).and_then(|u| {
                let fraction = |name: &str, default: f64| m.attribute(name).and_then(|v| v.parse::<svgtypes::Length>().ok()).map_or(default, |l| if l.unit == svgtypes::LengthUnit::Percent { l.number / 100.0 } else { l.number });
                let (x, y, w, h) = (fraction("x", -0.1), fraction("y", -0.1), fraction("width", 1.2), fraction("height", 1.2));
                map_rect(u, non_empty(Rect::new(x, y, x + w, y + h)))
            })
        };
        let content = if m.attribute("maskContentUnits").map(str::trim) == Some("objectBoundingBox") { Builder::bbox_units(bbox) } else { Some(Affine::IDENTITY) };
        let mut shapes = Vec::new();
        if let (Some(_), Some(space)) = (rect, content) {
            let mut visited = HashSet::new();
            visited.insert(m.id());
            for c in m.children() {
                self.mask_content(c, space, &mut visited, &mut shapes);
            }
        }
        SvgHitMask { rect, shapes }
    }

    /// The painted shapes of a mask's content element `c` under `space` (groups, anchors,
    /// switches' first passing child, `use`s, shapes, paths, texts and images by their box);
    /// an element that is not displayed or not visible paints nothing, and neither does what is
    /// under it.
    fn mask_content(&self, c: roxmltree::Node<'d, 'd>, space: Affine, visited: &mut HashSet<roxmltree::NodeId>, out: &mut Vec<SvgHitShape>) {
        if !c.is_element() || c.tag_name().namespace() != Some(SVG_NS) || self.display_none(c) || !self.visibility_visible(c) || !self.has_features(c) {
            return;
        }
        let own = space * parse_transform(c);
        let scale = own.as_coeffs();
        let width_scale = ((scale[0] * scale[3] - scale[1] * scale[2]).abs()).sqrt();
        match c.tag_name().name() {
            "g" | "a" => {
                for k in c.children() {
                    self.mask_content(k, own, visited, out);
                }
            }
            "switch" => {
                if let Some(k) = c.children().filter(|k| k.is_element() && k.tag_name().namespace() == Some(SVG_NS)).find(|k| self.has_features(*k)) {
                    self.mask_content(k, own, visited, out);
                }
            }
            "use" => {
                if let Some(t) = self.reference(c, &["href"]).filter(|t| visited.insert(t.id())) {
                    let moved = own * Affine::translate((self.num(c, "x", Axis::X), self.num(c, "y", Axis::Y)));
                    self.mask_content(t, moved, visited, out);
                    visited.remove(&t.id());
                }
            }
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
                let Some(path) = self.outline(c) else { return };
                let fill = !self.inherited(c, "fill").unwrap_or_else(|| "black".to_string()).eq_ignore_ascii_case("none");
                let stroke_width = self.inherited(c, "stroke-width").and_then(|v| self.length(&v, Axis::Other, 16.0)).unwrap_or(1.0);
                let stroke = !self.inherited(c, "stroke").unwrap_or_else(|| "none".to_string()).eq_ignore_ascii_case("none") && stroke_width > 0.0;
                let even_odd = self.inherited(c, "fill-rule").is_some_and(|r| r.eq_ignore_ascii_case("evenodd"));
                out.push(SvgHitShape { path: own * path, even_odd, fill, stroke, stroke_width: stroke_width * width_scale });
            }
            "text" => {
                if let Some(LeafFacts::Text(Some(r))) = (self.leaf)(c) {
                    out.push(SvgHitShape { path: own * r.to_path(0.1), even_odd: false, fill: true, stroke: false, stroke_width: 0.0 });
                }
            }
            "image" => {
                let (x, y, w, h) = (self.num(c, "x", Axis::X), self.num(c, "y", Axis::Y), self.num(c, "width", Axis::X), self.num(c, "height", Axis::Y));
                let facts = (self.leaf)(c);
                let size = match facts {
                    Some(LeafFacts::Image(Some(size))) => Some(size),
                    Some(LeafFacts::NestedDocument) => Some((w, h)),
                    _ => None,
                };
                if let Some(size) = size
                    && w > 0.0
                    && h > 0.0
                {
                    let placed = if matches!(facts, Some(LeafFacts::NestedDocument)) { Rect::new(x, y, x + w, y + h) } else { placed_picture(size, Rect::new(x, y, x + w, y + h), c.attribute("preserveAspectRatio")) };
                    out.push(SvgHitShape { path: own * placed.to_path(0.1), even_odd: false, fill: true, stroke: false, stroke_width: 0.0 });
                }
            }
            _ => {}
        }
    }

    /// A text's box made a whole number of units wide as the mirrored library measures a text of
    /// one piece (the drawn advance rounded up; see the module's text for texts split into
    /// pieces), placed by the text's `text-anchor` (start keeps the left edge, middle the
    /// centre, end the right edge).
    fn whole_width(&self, e: roxmltree::Node, r: Rect) -> Rect {
        let width = r.width();
        let whole = (width - 1e-9).ceil().max(0.0);
        let anchor = e.ancestors().filter(|a| a.is_element()).find_map(|a| self.property(a, "text-anchor").filter(|v| !v.eq_ignore_ascii_case("inherit"))).unwrap_or_default();
        match anchor.as_str() {
            "middle" => {
                let c = (r.x0 + r.x1) / 2.0;
                Rect::new(c - whole / 2.0, r.y0, c + whole / 2.0, r.y1)
            }
            "end" => Rect::new(r.x1 - whole, r.y0, r.x1, r.y1),
            _ => Rect::new(r.x0, r.y0, r.x0 + whole, r.y1),
        }
    }

    /// Compiles every element child of `e` under node `i`; returns which are displayed.
    fn children(&mut self, e: roxmltree::Node<'d, 'd>, i: usize, total: Affine, in_marker: bool) -> Vec<bool> {
        let mut shown = Vec::new();
        for c in e.children() {
            if let Some((_, s)) = self.compile(c, Some(i), total, in_marker) {
                shown.push(s);
            }
        }
        shown
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_use(&mut self, e: roxmltree::Node<'d, 'd>, parent: Option<usize>, parent_total: Affine, visible: bool, displayed: bool, features: bool, in_marker: bool) -> usize {
        let (x, y) = (self.num(e, "x", Axis::X), self.num(e, "y", Axis::Y));
        let mut width = self.length_of(e, "width", Axis::X, None).filter(|w| *w > 0.0).unwrap_or(self.viewport.0);
        let mut height = self.length_of(e, "height", Axis::Y, None).filter(|h| *h > 0.0).unwrap_or(self.viewport.1);
        let target = self.reference(e, &["href"]).filter(|t| !self.active_refs.contains(&t.id()) && !t.ancestors().any(|a| a.id() == e.id()));
        let is_symbol = target.is_some_and(|t| t.tag_name().name() == "symbol");
        let mut transform = parse_transform(e);
        if !is_symbol {
            transform = transform * Affine::translate((x, y));
        }
        if let Some(t) = target.filter(|t| t.tag_name().name() == "svg")
            && let Some(vb) = t.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
            && vb.w.abs() > f64::EPSILON
            && vb.h.abs() > f64::EPSILON
            && (width - vb.w).abs() > f64::EPSILON
            && (height - vb.h).abs() > f64::EPSILON
        {
            transform = transform * Affine::scale_non_uniform(width / vb.w, height / vb.h);
        }
        let mut n = Builder::node(e, SvgElementKind::Use, transform, parent_total);
        n.visible = visible && displayed;
        n.renderable = features && visible && displayed;
        let renderable = n.renderable;
        let i = self.push(n, parent);
        let Some(target) = target.filter(|_| renderable) else {
            self.nodes[i].renderable = false;
            return i;
        };
        let total = self.nodes[i].total_transform;
        self.active_refs.insert(target.id());
        let child = if is_symbol {
            if let Some(w) = self.length_of(target, "width", Axis::X, None) {
                width = w;
            }
            if let Some(h) = self.length_of(target, "height", Axis::Y, None) {
                height = h;
            }
            self.compile_symbol(target, i, total, x, y, width, height, in_marker)
        } else {
            self.compile(target, Some(i), total, in_marker).map(|(c, _)| c)
        };
        self.active_refs.remove(&target.id());
        match child {
            Some(_) => self.finish_bounds(i, None, &[]),
            None => self.nodes[i].renderable = false,
        }
        i
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_symbol(&mut self, s: roxmltree::Node<'d, 'd>, parent: usize, parent_total: Affine, x: f64, y: f64, w: f64, h: f64, in_marker: bool) -> Option<usize> {
        if !self.has_features(s) || !self.visibility_visible(s) || self.display_none(s) {
            return None;
        }
        let view_box = s.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok());
        let transform = parse_transform(s) * view_box_transform(view_box, s.attribute("preserveAspectRatio"), x, y, w, h);
        let mut n = Builder::node(s, SvgElementKind::Fragment, transform, parent_total);
        n.renderable = true;
        let i = self.push(n, Some(parent));
        let total = self.nodes[i].total_transform;
        let shown = self.children(s, i, total, in_marker);
        self.finish_bounds(i, None, &shown);
        Some(i)
    }

    /// The outline of a path or basic shape in its own coordinates (None: nothing to draw).
    fn outline(&self, e: roxmltree::Node) -> Option<BezPath> {
        let num = |n: &str, axis: Axis| self.num(e, n, axis);
        match e.tag_name().name() {
            "path" => {
                let d = e.attribute("d")?;
                let mut p = BezPath::new();
                for seg in svgtypes::SimplifyingPathParser::from(d) {
                    match seg.ok()? {
                        svgtypes::SimplePathSegment::MoveTo { x, y } => p.move_to((x, y)),
                        svgtypes::SimplePathSegment::LineTo { x, y } => p.line_to((x, y)),
                        svgtypes::SimplePathSegment::Quadratic { x1, y1, x, y } => p.quad_to((x1, y1), (x, y)),
                        svgtypes::SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => p.curve_to((x1, y1), (x2, y2), (x, y)),
                        svgtypes::SimplePathSegment::ClosePath => p.close_path(),
                    }
                }
                (!p.elements().is_empty()).then_some(p)
            }
            "rect" => {
                let (x, y, w, h) = (num("x", Axis::X), num("y", Axis::Y), num("width", Axis::X), num("height", Axis::Y));
                (w > 0.0 && h > 0.0).then(|| Rect::new(x, y, x + w, y + h).to_path(0.1)).or_else(|| Some(BezPath::new()))
            }
            "circle" => {
                let (cx, cy, r) = (num("cx", Axis::X), num("cy", Axis::Y), num("r", Axis::Other));
                Some(if r > 0.0 { kurbo::Circle::new((cx, cy), r).to_path(0.1) } else { BezPath::new() })
            }
            "ellipse" => {
                let (cx, cy, rx, ry) = (num("cx", Axis::X), num("cy", Axis::Y), num("rx", Axis::X), num("ry", Axis::Y));
                Some(if rx > 0.0 && ry > 0.0 { kurbo::Ellipse::new((cx, cy), (rx, ry), 0.0).to_path(0.1) } else { BezPath::new() })
            }
            "line" => {
                let mut p = BezPath::new();
                p.move_to((num("x1", Axis::X), num("y1", Axis::Y)));
                p.line_to((num("x2", Axis::X), num("y2", Axis::Y)));
                Some(p)
            }
            "polyline" | "polygon" => {
                let points: Vec<(f64, f64)> = svgtypes::PointsParser::from(e.attribute("points")?).collect();
                let mut p = BezPath::new();
                for (k, (x, y)) in points.iter().enumerate() {
                    if k == 0 {
                        p.move_to((*x, *y));
                    } else {
                        p.line_to((*x, *y));
                    }
                }
                if e.tag_name().name() == "polygon" && !points.is_empty() {
                    p.close_path();
                }
                Some(p)
            }
            _ => None,
        }
    }

    /// The marker nodes of a path or shape: start, every mid vertex, end (the vertex rules of the
    /// mirrored library: a curve's control points are not vertices; a closed subpath's end gets a
    /// mid marker turned by the closing segment).
    fn markers(&mut self, e: roxmltree::Node<'d, 'd>, owner: usize, path: &BezPath, parent_total: Affine) {
        let marker = |b: &Builder<'a, 'd>, name: &str| -> Option<roxmltree::Node<'d, 'd>> {
            let v = b.property(e, name)?;
            let id = v.trim().strip_prefix("url(")?.strip_suffix(')')?.trim().trim_matches(|c| c == '\'' || c == '"').strip_prefix('#')?.to_string();
            b.ids.get(id.as_str()).copied().filter(|m| m.tag_name().name() == "marker")
        };
        // The vertices: (point, kind) with kind 0 move, 1 line, 2 curve end, 3 curve control, and
        // whether the subpath closes after it.
        let mut points: Vec<(kurbo::Point, u8, bool)> = Vec::new();
        for el in path.elements() {
            match *el {
                kurbo::PathEl::MoveTo(p) => points.push((p, 0, false)),
                kurbo::PathEl::LineTo(p) => points.push((p, 1, false)),
                kurbo::PathEl::QuadTo(a, p) => {
                    // A quadratic is a cubic to the mirrored library's vertex walk.
                    points.push((a, 3, false));
                    points.push((a, 3, false));
                    points.push((p, 2, false));
                }
                kurbo::PathEl::CurveTo(a, b2, p) => {
                    points.push((a, 3, false));
                    points.push((b2, 3, false));
                    points.push((p, 2, false));
                }
                kurbo::PathEl::ClosePath => {
                    if let Some(last) = points.last_mut() {
                        last.2 = true;
                    }
                }
            }
        }
        let n = points.len();
        if n == 0 {
            return;
        }
        let total = if self.nodes[owner].total_transform == Affine::IDENTITY { parent_total } else { self.nodes[owner].total_transform };
        let stroke_width = self.property(e, "stroke-width").and_then(|v| self.length(&v, Axis::Other, 16.0)).unwrap_or(1.0);
        let subpath_start = |index: usize| (0..=index).rev().find(|k| points[*k].1 == 0).unwrap_or(0);
        if let Some(m) = marker(self, "marker-start") {
            let p1 = points[0].0;
            let mut k = 1;
            while k < n && points[k].0 == p1 {
                k += 1;
            }
            let p2 = if n == 1 { p1 } else { points[k.min(n - 1)].0 };
            self.marker(m, owner, p1, angle(p1, p2), true, total, stroke_width);
        }
        if let Some(m) = marker(self, "marker-mid")
            && n > 1
        {
            let mut bezier: i32 = -1;
            for k in 1..n.saturating_sub(1) {
                bezier = if matches!(points[k].1, 2 | 3) { (bezier + 1) % 3 } else { -1 };
                if bezier != -1 && bezier != 2 {
                    continue;
                }
                let a = (angle(points[k - 1].0, points[k].0) + angle(points[k].0, points[k + 1].0)) / 2.0;
                self.marker(m, owner, points[k].0, a, false, total, stroke_width);
            }
            if points[n - 1].2 {
                let last = n - 1;
                let start = subpath_start(last);
                let mut previous = last - 1;
                while previous > start && points[previous].0 == points[last].0 {
                    previous -= 1;
                }
                let a = (angle(points[previous].0, points[last].0) + angle(points[last].0, points[start].0)) / 2.0;
                self.marker(m, owner, points[last].0, a, false, total, stroke_width);
            }
        }
        if let Some(m) = marker(self, "marker-end") {
            let mut k = n - 1;
            let mut p1 = points[k].0;
            if points[k].2 {
                p1 = points[subpath_start(k)].0;
            }
            if n > 1 {
                k -= 1;
                while k > 0 && points[k].0 == p1 {
                    k -= 1;
                }
            }
            let p2 = if n == 1 { p1 } else { points[k].0 };
            self.marker(m, owner, p1, angle(p2, points[n - 1].0), false, total, stroke_width);
        }
    }

    /// One marker node at `at`, turned by `auto_angle` (degrees) when its orient is auto (half
    /// a turn more for `auto-start-reverse` at the start).
    #[allow(clippy::too_many_arguments)]
    fn marker(&mut self, m: roxmltree::Node<'d, 'd>, owner: usize, at: kurbo::Point, auto_angle: f64, is_start: bool, total: Affine, stroke_width: f64) {
        if self.active_refs.contains(&m.id()) {
            return;
        }
        let Some(content) = m.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(SVG_NS) && matches!(c.tag_name().name(), "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "g" | "use" | "image" | "text" | "svg" | "switch" | "a")) else {
            return;
        };
        let orient = m.attribute("orient").unwrap_or("0").trim();
        let angle_deg = match orient {
            "auto" => auto_angle,
            "auto-start-reverse" => auto_angle + if is_start { 180.0 } else { 0.0 },
            a => a.trim_end_matches("deg").parse::<f64>().unwrap_or(0.0),
        };
        let ref_x = self.num(m, "refX", Axis::X);
        let ref_y = self.num(m, "refY", Axis::Y);
        let mw = self.length_of(m, "markerWidth", Axis::Other, Some(3.0)).unwrap_or(3.0);
        let mh = self.length_of(m, "markerHeight", Axis::Other, Some(3.0)).unwrap_or(3.0);
        let mut matrix = Affine::translate((at.x, at.y)) * Affine::rotate(angle_deg.to_radians());
        if m.attribute("markerUnits").map(str::trim) != Some("userSpaceOnUse") {
            matrix *= Affine::scale(stroke_width);
            let vb = m.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok());
            let (vw, vh) = vb.map_or((0.0, 0.0), |v| (v.w, v.h));
            let fw = if vw <= 0.0 { 1.0 } else { mw / vw };
            let fh = if vh <= 0.0 { 1.0 } else { mh / vh };
            let s = fw.min(fh);
            matrix = matrix * Affine::translate((-ref_x * s, -ref_y * s)) * Affine::scale(s);
        } else {
            matrix *= Affine::translate((-ref_x, -ref_y));
        }
        let transform = parse_transform(m) * matrix;
        let mut n = Builder::node(m, SvgElementKind::Marker, transform, total);
        n.renderable = true;
        let i = self.push(n, Some(owner));
        let node_total = self.nodes[i].total_transform;
        self.active_refs.insert(m.id());
        let child = self.compile(content, Some(i), node_total, true);
        self.active_refs.remove(&m.id());
        match child {
            Some((c, _)) => {
                // The content is drawn whatever its own display and visibility say.
                self.nodes[c].visible = true;
                self.finish_bounds(i, None, &[]);
            }
            None => {
                self.nodes[owner].children.pop();
                self.nodes.pop();
            }
        }
    }
}

/// The direction from `a` to `b`, degrees.
fn angle(a: kurbo::Point, b: kurbo::Point) -> f64 {
    (b.y - a.y).atan2(b.x - a.x).to_degrees()
}
