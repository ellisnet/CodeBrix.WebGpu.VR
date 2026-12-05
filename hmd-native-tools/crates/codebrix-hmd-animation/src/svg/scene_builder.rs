//! Crate-internal: usvg's resolved tree -> [`SvgScene`] (plain data), with the report of what
//! the renderer cannot draw. Our own code on usvg's public tree API; nothing here comes from
//! another SVG renderer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use kurbo::{Affine, BezPath, Rect};
use usvg::roxmltree;

use crate::color::Color;
use crate::paths::{PathFillRule, PathGeometry};
use crate::svg::drawing_svg_warning::{DrawingSvgWarningKind, WarningList};
use crate::svg::svg_group_node::*;
use crate::svg::svg_leaf_nodes::*;
use crate::svg::svg_paint::*;
use crate::svg::svg_scene::*;
use crate::svg::svg_stroke::*;

/// The prefix of the private marker a resolver puts in front of an external image href so that
/// usvg keeps the image node and the scene can turn it back into `SvgImageSource::Href`.
pub(crate) const HREF_MARKER: &[u8] = b"\0codebrix-svg-href\0";

pub(crate) fn affine(t: usvg::Transform) -> Affine {
    Affine::new([t.sx as f64, t.ky as f64, t.kx as f64, t.sy as f64, t.tx as f64, t.ty as f64])
}

fn rect(r: usvg::Rect) -> Rect {
    Rect::new(r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64)
}

pub(crate) fn bez(path: &usvg::tiny_skia_path::Path) -> BezPath {
    use usvg::tiny_skia_path::PathSegment;
    let mut b = BezPath::new();
    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => b.move_to((p.x as f64, p.y as f64)),
            PathSegment::LineTo(p) => b.line_to((p.x as f64, p.y as f64)),
            PathSegment::QuadTo(a, p) => b.quad_to((a.x as f64, a.y as f64), (p.x as f64, p.y as f64)),
            PathSegment::CubicTo(a, c, p) => b.curve_to((a.x as f64, a.y as f64), (c.x as f64, c.y as f64), (p.x as f64, p.y as f64)),
            PathSegment::Close => b.close_path(),
        }
    }
    b
}

fn color(c: usvg::Color, opacity: f32) -> Color {
    Color::from_rgba(c.red, c.green, c.blue, (opacity.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn spread(s: usvg::SpreadMethod) -> SvgSpread {
    match s {
        usvg::SpreadMethod::Pad => SvgSpread::Pad,
        usvg::SpreadMethod::Reflect => SvgSpread::Reflect,
        usvg::SpreadMethod::Repeat => SvgSpread::Repeat,
    }
}

fn stops(s: &[usvg::Stop]) -> Vec<SvgGradientStop> {
    s.iter().map(|s| SvgGradientStop { offset: s.offset().get(), color: color(s.color(), s.opacity().get()) }).collect()
}

fn blend(b: usvg::BlendMode) -> SvgBlendMode {
    use usvg::BlendMode as B;
    match b {
        B::Normal => SvgBlendMode::Normal,
        B::Multiply => SvgBlendMode::Multiply,
        B::Screen => SvgBlendMode::Screen,
        B::Overlay => SvgBlendMode::Overlay,
        B::Darken => SvgBlendMode::Darken,
        B::Lighten => SvgBlendMode::Lighten,
        B::ColorDodge => SvgBlendMode::ColorDodge,
        B::ColorBurn => SvgBlendMode::ColorBurn,
        B::HardLight => SvgBlendMode::HardLight,
        B::SoftLight => SvgBlendMode::SoftLight,
        B::Difference => SvgBlendMode::Difference,
        B::Exclusion => SvgBlendMode::Exclusion,
        B::Hue => SvgBlendMode::Hue,
        B::Saturation => SvgBlendMode::Saturation,
        B::Color => SvgBlendMode::Color,
        B::Luminosity => SvgBlendMode::Luminosity,
        B::PlusLighter => SvgBlendMode::PlusLighter,
    }
}

/// Builds the arena.
pub(crate) struct SceneBuilder<'w> {
    nodes: Vec<SvgSceneNode>,
    warnings: &'w mut WarningList,
    /// Paint servers converted once, shared by identity.
    linear: HashMap<*const usvg::LinearGradient, Arc<SvgLinearGradient>>,
    radial: HashMap<*const usvg::RadialGradient, Arc<SvgRadialGradient>>,
    patterns: HashMap<*const usvg::Pattern, Arc<SvgPattern>>,
    /// The ids of the elements with `vector-effect="non-scaling-stroke"` (usvg drops the
    /// property, so the crate reads it from the document and finds the paths by id).
    non_scaling: HashSet<String>,
    /// False: every element blends normally whatever its `mix-blend-mode` (the option of the same name).
    blend_modes: bool,
    /// The text elements' boxes by id (document coordinates).
    text_boxes: HashMap<String, Rect>,
    /// The nested SVG documents' sizes by their image's id (for the element tree).
    nested_sizes: HashMap<String, (f64, f64)>,
    /// The `<image>` elements' viewports (x, y, width, height) by id, read from the document.
    image_rects: HashMap<String, Rect>,
    /// The viewports of the `<image>` elements inside the separate documents drawn as nested
    /// pictures, by the ids they were parsed with (the document's own ones taking precedence).
    nested_image_rects: HashMap<String, Rect>,
}

impl<'w> SceneBuilder<'w> {
    pub(crate) fn new(warnings: &'w mut WarningList) -> SceneBuilder<'w> {
        SceneBuilder { nodes: Vec::new(), warnings, linear: HashMap::new(), radial: HashMap::new(), patterns: HashMap::new(), non_scaling: HashSet::new(), blend_modes: true, text_boxes: HashMap::new(), nested_sizes: HashMap::new(), image_rects: HashMap::new(), nested_image_rects: HashMap::new() }
    }

    /// The ids of the elements whose strokes do not scale (`vector-effect="non-scaling-stroke"`).
    pub(crate) fn with_non_scaling_strokes(mut self, ids: HashSet<String>) -> SceneBuilder<'w> {
        self.non_scaling = ids;
        self
    }

    /// The viewports of the `<image>` elements of the separate documents (see
    /// [`ExternalResolver::take_image_rects`](crate::svg::svg_external_documents::ExternalResolver::take_image_rects)):
    /// an image inside a nested document is clipped to ITS element's box as one of the document's own.
    pub(crate) fn with_nested_image_rects(mut self, rects: HashMap<String, Rect>) -> SceneBuilder<'w> {
        self.nested_image_rects = rects;
        self
    }

    /// Whether `mix-blend-mode` is drawn ([`DrawingSvgOptions::mix_blend_modes`](crate::svg::DrawingSvgOptions::mix_blend_modes)).
    pub(crate) fn with_blend_modes(mut self, on: bool) -> SceneBuilder<'w> {
        self.blend_modes = on;
        self
    }

    /// Converts the tree; `xml` is the (prepared) document the tree was parsed from.
    /// `forced`: the ids of shape / image targets that were given isolation="isolate" so that
    /// usvg made a group of their own for them.
    pub(crate) fn build(mut self, tree: &usvg::Tree, xml: &roxmltree::Document, forced: &HashSet<String>) -> SvgScene {
        self.image_rects = image_viewports(xml);
        for (id, r) in std::mem::take(&mut self.nested_image_rects) {
            self.image_rects.entry(id).or_insert(r);
        }
        for e in xml.descendants().filter(|n| n.is_element() && n.attribute("kernelUnitLength").is_some() && matches!(n.tag_name().name(), "feConvolveMatrix" | "feDiffuseLighting" | "feSpecularLighting")) {
            let what = e.tag_name().name();
            self.warnings.add(DrawingSvgWarningKind::FilterAttributeIgnored, format!("{what} kernelUnitLength is ignored: {} one pixel of the filter's raster.", if what == "feConvolveMatrix" { "the kernel steps" } else { "surface normals step" }));
        }
        let root = self.group(tree.root(), None, true);
        let size = (tree.size().width() as f64, tree.size().height() as f64);
        let view_box = xml
            .root_element()
            .attribute("viewBox")
            .and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
            .map(|v| Rect::new(v.x, v.y, v.x + v.w, v.y + v.h))
            .unwrap_or(Rect::new(0.0, 0.0, size.0, size.1));
        let nodes = self.nodes;
        let mut scene = SvgScene { owner_of: vec![Vec::new(); nodes.len()], nodes, root, parts: Vec::new(), part_index: HashMap::new(), size, view_box, own_style: HashMap::new(), text_boxes: self.text_boxes, nested_sizes: self.nested_sizes };
        collect_parts(&mut scene, xml, forced);
        scene
    }

    fn push(&mut self, node: SvgSceneNode) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn group(&mut self, g: &usvg::Group, parent: Option<usize>, main_tree: bool) -> usize {
        let index = self.push(SvgSceneNode {
            id: g.id().to_string(),
            transform: affine(g.transform()),
            parent,
            document_bounds: if main_tree { g.abs_bounding_box().map(rect) } else { None },
            kind: SvgNodeKind::Group(SvgGroupNode { opacity: g.opacity().get(), blend: if self.blend_modes { blend(g.blend_mode()) } else { SvgBlendMode::Normal }, isolate: g.isolate(), clip: None, mask: None, blur_std_deviation: None, has_undrawn_filter: false, filters: Vec::new(), children: Vec::new() }),
        });
        let clip = g.clip_path().map(|c| self.clip(c));
        let mask = g.mask().map(|m| self.mask(m));
        let filters = self.filters(g);
        let mut children = Vec::new();
        for child in g.children() {
            if let Some(c) = self.node(child, index, main_tree) {
                children.push(c);
            }
        }
        if let SvgNodeKind::Group(n) = &mut self.nodes[index].kind {
            n.clip = clip;
            n.mask = mask;
            n.filters = filters;
            n.children = children;
        }
        index
    }

    /// The group's filters as scene data (every primitive is drawn; an feImage's content becomes
    /// a group of the arena, walked like a pattern's tile).
    fn filters(&mut self, g: &usvg::Group) -> Vec<Arc<crate::svg::svg_filter::SvgFilter>> {
        let mut out = Vec::new();
        for f in g.filters() {
            let converted = crate::svg::svg_filter::convert(f, &mut |root| self.group(root, None, false));
            out.push(Arc::new(converted));
        }
        out
    }

    fn clip(&mut self, c: &usvg::ClipPath) -> SvgClip {
        let content = self.group(c.root(), None, false);
        SvgClip { id: c.id().to_string(), transform: affine(c.transform()), content, clip: c.clip_path().map(|n| Box::new(self.clip(n))) }
    }

    fn mask(&mut self, m: &usvg::Mask) -> SvgMask {
        let content = self.group(m.root(), None, false);
        let kind = match m.kind() {
            usvg::MaskType::Luminance => SvgMaskKind::Luminance,
            usvg::MaskType::Alpha => SvgMaskKind::Alpha,
        };
        let r = m.rect();
        SvgMask { id: m.id().to_string(), rect: Rect::new(r.left() as f64, r.top() as f64, r.right() as f64, r.bottom() as f64), kind, content, mask: m.mask().map(|n| Box::new(self.mask(n))) }
    }

    fn paint(&mut self, p: &usvg::Paint) -> SvgPaint {
        match p {
            usvg::Paint::Color(c) => SvgPaint::Solid(color(*c, 1.0)),
            usvg::Paint::LinearGradient(lg) => {
                let key = Arc::as_ptr(lg);
                if let Some(v) = self.linear.get(&key) {
                    return SvgPaint::Linear(v.clone());
                }
                let v = Arc::new(SvgLinearGradient { id: lg.id().to_string(), start: (lg.x1() as f64, lg.y1() as f64), end: (lg.x2() as f64, lg.y2() as f64), transform: affine(lg.transform()), spread: spread(lg.spread_method()), stops: stops(lg.stops()) });
                self.linear.insert(key, v.clone());
                SvgPaint::Linear(v)
            }
            usvg::Paint::RadialGradient(rg) => {
                let key = Arc::as_ptr(rg);
                if let Some(v) = self.radial.get(&key) {
                    return SvgPaint::Radial(v.clone());
                }
                let v = Arc::new(SvgRadialGradient { id: rg.id().to_string(), center: (rg.cx() as f64, rg.cy() as f64), radius: rg.r().get() as f64, focal: (rg.fx() as f64, rg.fy() as f64), focal_radius: rg.fr().get() as f64, transform: affine(rg.transform()), spread: spread(rg.spread_method()), stops: stops(rg.stops()) });
                self.radial.insert(key, v.clone());
                SvgPaint::Radial(v)
            }
            usvg::Paint::Pattern(pt) => {
                // usvg resolves a pattern per painted element (its units against that element's
                // box): one scene pattern per resolved pattern, shared by identity.
                let key = Arc::as_ptr(pt);
                if let Some(v) = self.patterns.get(&key) {
                    return SvgPaint::Pattern(v.clone());
                }
                let content = self.group(pt.root(), None, false);
                let v = Arc::new(SvgPattern { id: pt.id().to_string(), rect: rect(pt.rect().to_rect()), transform: affine(pt.transform()), content });
                self.patterns.insert(key, v.clone());
                SvgPaint::Pattern(v)
            }
        }
    }

    fn node(&mut self, n: &usvg::Node, parent: usize, main_tree: bool) -> Option<usize> {
        match n {
            usvg::Node::Group(g) => Some(self.group(g, Some(parent), main_tree)),
            usvg::Node::Path(p) => {
                let fill = p.fill().map(|f| SvgFill {
                    paint: self.paint(f.paint()),
                    opacity: f.opacity().get(),
                    rule: match f.rule() {
                        usvg::FillRule::NonZero => SvgFillRule::NonZero,
                        usvg::FillRule::EvenOdd => SvgFillRule::EvenOdd,
                    },
                });
                let non_scaling_stroke = !p.id().is_empty() && self.non_scaling.contains(p.id());
                let stroke = p.stroke().map(|s| SvgStroke {
                    paint: self.paint(s.paint()),
                    opacity: s.opacity().get(),
                    width: s.width().get(),
                    cap: match s.linecap() {
                        usvg::LineCap::Butt => SvgLineCap::Butt,
                        usvg::LineCap::Round => SvgLineCap::Round,
                        usvg::LineCap::Square => SvgLineCap::Square,
                    },
                    join: match s.linejoin() {
                        usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => SvgLineJoin::Miter,
                        usvg::LineJoin::Round => SvgLineJoin::Round,
                        usvg::LineJoin::Bevel => SvgLineJoin::Bevel,
                    },
                    miter_limit: s.miterlimit().get(),
                    dash_array: s.dasharray().map(|d| d.to_vec()),
                    dash_offset: s.dashoffset(),
                    non_scaling: non_scaling_stroke,
                });
                Some(self.push(SvgSceneNode {
                    id: p.id().to_string(),
                    transform: Affine::IDENTITY,
                    parent: Some(parent),
                    document_bounds: if main_tree { p.abs_bounding_box().map(rect) } else { None },
                    kind: SvgNodeKind::Path(SvgPathNode {
                        path: Arc::new(bez(p.data())),
                        fill,
                        stroke,
                        paint_order: match p.paint_order() {
                            usvg::PaintOrder::FillAndStroke => SvgPaintOrder::FillAndStroke,
                            usvg::PaintOrder::StrokeAndFill => SvgPaintOrder::StrokeAndFill,
                        },
                        visible: p.is_visible(),
                        anti_alias: p.rendering_mode().use_shape_antialiasing(),
                        non_scaling_stroke,
                    }),
                }))
            }
            usvg::Node::Image(img) => {
                let source = match img.kind() {
                    usvg::ImageKind::PNG(b) if b.len() >= 33 && b[33..].starts_with(HREF_MARKER) => SvgImageSource::Href(String::from_utf8_lossy(&b[33 + HREF_MARKER.len()..]).into_owned()),
                    usvg::ImageKind::PNG(b) => SvgImageSource::Encoded { format: "png", bytes: b.clone() },
                    usvg::ImageKind::JPEG(b) => SvgImageSource::Encoded { format: "jpeg", bytes: b.clone() },
                    usvg::ImageKind::GIF(b) => SvgImageSource::Encoded { format: "gif", bytes: b.clone() },
                    usvg::ImageKind::WEBP(b) => SvgImageSource::Encoded { format: "webp", bytes: b.clone() },
                    usvg::ImageKind::SVG(sub) => return Some(self.nested_document(img, sub, parent, main_tree)),
                };
                // An href inside a separate document is keyed by that document (SvgExternalDocuments::picture_key):
                // messages show it as written.
                let written = match &source {
                    SvgImageSource::Href(key) => crate::svg::svg_external_documents::written_href(key),
                    SvgImageSource::Encoded { .. } => "",
                };
                let message = match &source {
                    // A separate SVG document whose text was not supplied: say which, and how it is supplied.
                    SvgImageSource::Href(_) if crate::svg::svg_external_documents::names_svg_document(written) => format!("The <image> href '{written}' names a separate SVG document whose text was not supplied (the crate reads no file): it is not drawn. Supply it in DrawingSvgOptions::external_documents (C#: load the document from its file, so that the documents it names are read beside it)."),
                    SvgImageSource::Href(_) => format!("The document draws the external picture '{written}' (never fetched by the crate): supply its decoded pixels for the image record to be drawn."),
                    SvgImageSource::Encoded { format, .. } => format!("The document draws an embedded {format} picture (never decoded by the crate): supply its decoded pixels for the image record to be drawn."),
                };
                self.warnings.add(DrawingSvgWarningKind::ImageNeedsPixels, message);
                let size = img.size();
                Some(self.push(SvgSceneNode {
                    id: img.id().to_string(),
                    transform: Affine::IDENTITY,
                    parent: Some(parent),
                    document_bounds: if main_tree { Some(rect(img.abs_bounding_box())) } else { None },
                    kind: SvgNodeKind::Image(SvgImageNode {
                        source,
                        size: (size.width() as f64, size.height() as f64),
                        smooth: matches!(img.rendering_mode(), usvg::ImageRendering::OptimizeQuality | usvg::ImageRendering::Smooth | usvg::ImageRendering::HighQuality),
                        visible: img.is_visible(),
                    }),
                }))
            }
            // SVG text, laid out by usvg (its `text` feature) with the fonts the application
            // supplied and turned into paths: its flattened group carries the text element's id.
            usvg::Node::Text(t) => {
                // The text's own box as SVG defines it (advances and the fonts' ascent and
                // descent, not the ink) in the text's own coordinates, for the element tree.
                if main_tree && !t.id().is_empty() {
                    self.text_boxes.insert(t.id().to_string(), rect(t.bounding_box()));
                }
                Some(self.group(t.flattened(), Some(parent), main_tree))
            }
        }
    }
}

impl SceneBuilder<'_> {
    /// An `<image>` whose picture is an SVG document (embedded as a `data:` URL, or a separate
    /// document whose text the application supplied; usvg parses either with the same options,
    /// the supplied fonts included): the nested document's own scene,
    /// drawn as vector content in the image's box - 0,0 .. its size, where usvg's wrapping group
    /// has placed it by `preserveAspectRatio` - and clipped to that box (the document's
    /// viewport, as the C# library clips a nested picture to its viewport). Its ids are the nested
    /// document's own: none of them is a part of the outer document.
    fn nested_document(&mut self, img: &usvg::Image, sub: &usvg::Tree, parent: usize, main_tree: bool) -> usize {
        let size = img.size();
        // usvg wraps the image in a group that carries the element's id and places the picture
        // (0,0 .. its size) in the element's box by `preserveAspectRatio`; the nested document's
        // viewport is the element's whole box (SVG's rule for an SVG picture, and the C# library's
        // clip): mapped back into the picture's coordinates through that group's transform. A box
        // that cannot be read falls back to the picture's own extent.
        let owner = self.nodes[parent].id.clone();
        let placement = self.nodes[parent].transform;
        let viewport = match self.image_rects.get(&owner) {
            Some(r) if placement.determinant().abs() > 1e-12 => placement.inverse().transform_rect_bbox(*r),
            _ => Rect::new(0.0, 0.0, size.width() as f64, size.height() as f64),
        };
        if main_tree && !owner.is_empty() {
            self.nested_sizes.insert(owner, (size.width() as f64, size.height() as f64));
        }
        let index = self.push(SvgSceneNode {
            id: img.id().to_string(),
            transform: Affine::IDENTITY,
            parent: Some(parent),
            document_bounds: if main_tree { Some(rect(img.abs_bounding_box())) } else { None },
            kind: SvgNodeKind::Group(SvgGroupNode { opacity: 1.0, blend: SvgBlendMode::Normal, isolate: false, clip: None, mask: None, blur_std_deviation: None, has_undrawn_filter: false, filters: Vec::new(), children: Vec::new() }),
        });
        // The viewport clip: a group of one rectangle (a clip path's content).
        let clip_group = self.push(SvgSceneNode {
            id: String::new(),
            transform: Affine::IDENTITY,
            parent: None,
            document_bounds: None,
            kind: SvgNodeKind::Group(SvgGroupNode { opacity: 1.0, blend: SvgBlendMode::Normal, isolate: false, clip: None, mask: None, blur_std_deviation: None, has_undrawn_filter: false, filters: Vec::new(), children: Vec::new() }),
        });
        let clip_rect = self.push(SvgSceneNode {
            id: String::new(),
            transform: Affine::IDENTITY,
            parent: Some(clip_group),
            document_bounds: None,
            kind: SvgNodeKind::Path(SvgPathNode {
                path: Arc::new(kurbo::Shape::to_path(&viewport, 0.1)),
                fill: Some(SvgFill { paint: SvgPaint::Solid(Color::BLACK), opacity: 1.0, rule: SvgFillRule::NonZero }),
                stroke: None,
                paint_order: SvgPaintOrder::FillAndStroke,
                visible: true,
                anti_alias: true,
                non_scaling_stroke: false,
            }),
        });
        if let SvgNodeKind::Group(g) = &mut self.nodes[clip_group].kind {
            g.children.push(clip_rect);
        }
        let content = self.group(sub.root(), Some(index), false);
        if let SvgNodeKind::Group(g) = &mut self.nodes[index].kind {
            g.clip = Some(SvgClip { id: String::new(), transform: Affine::IDENTITY, content: clip_group, clip: None });
            g.children.push(content);
        }
        if !img.is_visible() {
            // A hidden image draws nothing (usvg keeps its node): its content is left out.
            if let SvgNodeKind::Group(g) = &mut self.nodes[index].kind {
                g.children.clear();
            }
        }
        index
    }
}

/// The viewports (x, y, width, height) of the document's `<image>` elements that have an id:
/// plain numbers and pixels as they are, percentages of the root's viewBox (else its size);
/// elements without a readable width or height are left out.
pub(crate) fn image_viewports(xml: &roxmltree::Document) -> HashMap<String, Rect> {
    let root = xml.root_element();
    let base = root.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok()).map(|v| (v.w, v.h)).unwrap_or_else(|| {
        let n = |a: &str| root.attribute(a).and_then(|v| v.parse::<svgtypes::Length>().ok()).map_or(100.0, |l| l.number);
        (n("width"), n("height"))
    });
    let length = |e: roxmltree::Node, a: &str, full: f64| -> Option<f64> {
        let l = e.attribute(a)?.parse::<svgtypes::Length>().ok()?;
        match l.unit {
            svgtypes::LengthUnit::None | svgtypes::LengthUnit::Px => Some(l.number),
            svgtypes::LengthUnit::Percent => Some(l.number * full / 100.0),
            _ => None,
        }
    };
    let mut out = HashMap::new();
    for e in xml.descendants().filter(|n| n.is_element() && n.tag_name().name() == "image") {
        let (Some(id), Some(w), Some(h)) = (e.attribute("id"), length(e, "width", base.0), length(e, "height", base.1)) else { continue };
        let (x, y) = (length(e, "x", base.0).unwrap_or(0.0), length(e, "y", base.1).unwrap_or(0.0));
        if w > 0.0 && h > 0.0 {
            out.insert(id.to_string(), Rect::new(x, y, x + w, y + h));
        }
    }
    out
}

/// Finds the main-tree nodes of every id, their owners, and the base values.
fn collect_parts(scene: &mut SvgScene, xml: &roxmltree::Document, forced: &HashSet<String>) {
    let mut elements: HashMap<&str, roxmltree::Node> = HashMap::new();
    for e in xml.descendants().filter(|n| n.is_element()) {
        if let Some(id) = e.attribute("id") {
            elements.entry(id).or_insert(e);
        }
    }
    // Main tree only: walk from the root.
    let mut order = Vec::new();
    let mut stack = vec![scene.root];
    while let Some(i) = stack.pop() {
        order.push(i);
        let collect_mask = |n: &SvgSceneNode, out: &mut Vec<usize>| {
            if let SvgNodeKind::Group(g) = &n.kind {
                let mut m = g.mask.as_ref();
                while let Some(mask) = m {
                    out.push(mask.content);
                    m = mask.mask.as_deref();
                }
            }
        };
        let mut extra = Vec::new();
        collect_mask(&scene.nodes[i], &mut extra);
        if let SvgNodeKind::Group(g) = &scene.nodes[i].kind {
            for c in g.children.iter().rev() {
                stack.push(*c);
            }
        }
        stack.extend(extra);
    }
    for i in order {
        let id = scene.nodes[i].id.clone();
        if id.is_empty() {
            continue;
        }
        let element = elements.get(id.as_str());
        // A shape or image that is an animation target was given a group of its own (see
        // DrawingSvg::from_svg): that group is its owner, and its forced isolation is dropped.
        let mut owner = i;
        if !matches!(scene.nodes[i].kind, SvgNodeKind::Group(_)) && forced.contains(&id) {
            if let Some(p) = scene.nodes[i].parent {
                let own = scene.nodes[p].id.is_empty() && matches!(&scene.nodes[p].kind, SvgNodeKind::Group(g) if g.children.len() == 1 && g.isolate);
                if own {
                    owner = p;
                    if let SvgNodeKind::Group(g) = &mut scene.nodes[p].kind {
                        g.isolate = false;
                    }
                }
            }
        }
        let position = match scene.part_index.get(&id) {
            Some(p) => *p,
            None => {
                let transform_attribute = element.and_then(|e| e.attribute("transform")).and_then(|t| t.parse::<svgtypes::Transform>().ok()).map(|t| Affine::new([t.a, t.b, t.c, t.d, t.e, t.f])).unwrap_or(Affine::IDENTITY);
                let base = base_of(scene, owner);
                scene.parts.push(SvgPartInfo { id: id.clone(), element_name: element.map(|e| e.tag_name().name().to_string()).unwrap_or_default(), owners: Vec::new(), transform_attribute, document_bounds: None, base });
                scene.part_index.insert(id.clone(), scene.parts.len() - 1);
                scene.parts.len() - 1
            }
        };
        let bounds = scene.nodes[owner].document_bounds.or(scene.nodes[i].document_bounds);
        let part = &mut scene.parts[position];
        if !part.owners.contains(&owner) {
            part.owners.push(owner);
            part.document_bounds = match (part.document_bounds, bounds) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            };
            scene.owner_of[owner].push(position as u32);
        }
    }
}

fn base_of(scene: &SvgScene, owner: usize) -> SvgPartBase {
    let mut base = SvgPartBase::default();
    if let SvgNodeKind::Group(g) = &scene.nodes[owner].kind {
        base.opacity = g.opacity;
    }
    let mut stack = vec![owner];
    while let Some(i) = stack.pop() {
        match &scene.nodes[i].kind {
            SvgNodeKind::Group(g) => stack.extend(g.children.iter().rev().copied()),
            SvgNodeKind::Path(p) => {
                if let Some(f) = &p.fill {
                    if let SvgPaint::Solid(c) = f.paint {
                        base.fill = Some(c);
                    }
                    base.fill_opacity = f.opacity;
                }
                if let Some(s) = &p.stroke {
                    if let SvgPaint::Solid(c) = s.paint {
                        base.stroke = Some(c);
                    }
                    base.stroke_opacity = s.opacity;
                    base.stroke_width = s.width;
                    base.stroke_dash_offset = s.dash_offset;
                    base.stroke_dash_array = s.dash_array.clone();
                }
                base.path_length = PathGeometry::from_bez_path((*p.path).clone(), PathFillRule::NonZero).get_length();
                break;
            }
            SvgNodeKind::Image(_) => {}
        }
    }
    base
}
