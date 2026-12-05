//! `DrawingSvg`: a loaded SVG document (C# `DrawingSvg`): its scene as data, its parts, its own
//! animations and the report of what is not drawn or played. It takes the document's TEXT (or
//! bytes) from anywhere - the managed side, an embedded asset, a string the program writes - and never
//! reads a file, fetches anything or reads a clock. The separate SVG documents its `<image>`
//! elements name by href arrive the same way, as texts
//! ([`DrawingSvgOptions::external_documents`](crate::svg::DrawingSvgOptions::external_documents)).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use kurbo::Affine;
use usvg::roxmltree;

use crate::geometry::RectangleF;
use crate::svg::animation::css_animation::{self, StyleSheet};
use crate::svg::animation::smil_animation::{self, SMIL_ELEMENTS};
use crate::svg::animation::svg_value::AnimAttr;
use crate::svg::animation::svg_animations::SvgAnimations;
use crate::svg::drawing_svg_options::DrawingSvgOptions;
use crate::svg::drawing_svg_part::DrawingSvgPart;
use crate::svg::drawing_svg_warning::{DrawingSvgWarning, DrawingSvgWarningKind, WarningList};
use crate::svg::scene_builder::SceneBuilder;
use crate::svg::scene_walker::Walker;
use crate::svg::svg_draw_command::SvgDrawList;
use crate::svg::svg_part_override::SvgAnimationFrame;
use crate::svg::svg_element_tree::{self, LeafFacts, SvgElementTree};
use crate::svg::svg_external_documents::{self, ExternalResolver};
use crate::svg::svg_leaf_nodes::SvgImageSource;
use crate::svg::svg_scene::{SvgNodeKind, SvgScene};

/// The prefix of the ids the crate gives to animated elements that have none (so that their
/// overrides can find them). Never write ids with this prefix in a document.
pub const SYNTHETIC_ID_PREFIX: &str = "codebrix-svg-part-";

/// A loaded document (C# `DrawingSvg`). Immutable once loaded; share it with an `Arc` between
/// several [`DrawingSvgShape`](crate::svg::DrawingSvgShape)s.
#[derive(Clone, Debug)]
pub struct DrawingSvg {
    scene: SvgScene,
    /// The document's elements as the mirrored C# library's scene compiles them (C#'s node tree).
    elements: SvgElementTree,
    animations: SvgAnimations,
    warnings: Vec<DrawingSvgWarning>,
    /// True when the root's own attributes fix the document's box (see
    /// [`declares_size`](DrawingSvg::declares_size)).
    declares_size: bool,
    /// The box of what the document draws as loaded, worked out on first use.
    drawn_bounds: OnceLock<Option<RectangleF>>,
}

/// True when the root element's attributes fix the document's box, by the rule usvg sizes a
/// document by: a viewBox with a positive width and height, or a width and a height that are both
/// lengths other than percentages. Otherwise (no viewBox, and a width or height missing, not
/// readable or in percent) usvg takes the box from the drawing: from (0, 0) to the bottom-right
/// corner of what it draws, or its default size when that corner is not below and right of the
/// origin.
fn root_declares_size(root: roxmltree::Node) -> bool {
    let view_box = root.attribute("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok()).map(|v| v.w > 0.0 && v.h > 0.0).unwrap_or(false);
    if view_box {
        return true;
    }
    let absolute = |name: &str| root.attribute(name).and_then(|v| v.parse::<svgtypes::Length>().ok()).map(|l| l.unit != svgtypes::LengthUnit::Percent).unwrap_or(false);
    absolute("width") && absolute("height")
}

fn qualified_name_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() && !(bytes[i].is_ascii_whitespace() || bytes[i] == b'/' || bytes[i] == b'>') {
        i += 1;
    }
    i
}

/// The font families text in the tree names (not generic ones) that the supplied fonts lack.
fn find_missing_families(g: &usvg::Group, have: &[String], out: &mut Vec<String>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(c) => find_missing_families(c, have, out),
            usvg::Node::Text(t) => {
                for chunk in t.chunks() {
                    for span in chunk.spans() {
                        let named: Vec<&str> = span.font().families().iter().filter_map(|f| if let usvg::FontFamily::Named(s) = f { Some(s.as_str()) } else { None }).collect();
                        if !named.is_empty() && !named.iter().any(|f| have.iter().any(|h| h.eq_ignore_ascii_case(f))) {
                            let name = named.join(", ");
                            if !out.contains(&name) {
                                out.push(name);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        n.subroots(|s| find_missing_families(s, have, out));
    }
}

fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() }).map_err(|e| format!("The SVG is not well-formed XML ({e}); fix the markup and load it again."))
}

impl DrawingSvg {
    /// Loads a document from its markup (C# `FromSvg`). The error says what is wrong with it. A document the parsers
    /// underneath cannot take (a vendored SVG crate that panics on some malformed values instead of refusing them)
    /// is an error too, never a panic of the library: the application's markup must not be able to bring the host
    /// process down.
    pub fn from_svg(svg_markup: &str, options: &DrawingSvgOptions) -> Result<DrawingSvg, String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| DrawingSvg::from_svg_unguarded(svg_markup, options)))
            .unwrap_or_else(|_| Err("The SVG document could not be read: a value in it is malformed beyond what the parser accepts. Check the markup (sizes, view box, numbers).".to_string()))
    }

    fn from_svg_unguarded(svg_markup: &str, options: &DrawingSvgOptions) -> Result<DrawingSvg, String> {
        if svg_markup.trim().is_empty() {
            return Err("The SVG markup is empty; pass the document's text.".to_string());
        }
        let mut warnings = WarningList::default();
        let doc = parse_xml(svg_markup)?;
        if doc.root_element().tag_name().name() != "svg" {
            return Err("The document's root element is not <svg>; pass an SVG document.".to_string());
        }
        let declares_size = root_declares_size(doc.root_element());
        let mut text_seen = false;
        for e in doc.descendants().filter(|n| n.is_element()) {
            let name = e.tag_name().name();
            if name == "script" {
                warnings.add(DrawingSvgWarningKind::ScriptIgnored, "The document has a <script>: scripts never run (scripted animation is not played).");
            }
            if let Some(a) = e.attributes().find(|a| a.name().starts_with("on") && a.name().len() > 2) {
                warnings.add(DrawingSvgWarningKind::ScriptIgnored, format!("The event attribute '{}' is ignored: scripts never run.", a.name()));
            }
            if name == "text" && !text_seen {
                text_seen = true;
                if options.fonts.is_empty() {
                    warnings.add(DrawingSvgWarningKind::NoFontsRegistered, "The document has <text> but no font was supplied, so the text is not drawn. Pass the font's bytes in DrawingSvgOptions::fonts (the crate never uses a system font).");
                }
            }
            if name == "animateColor" || name == "discard" {
                warnings.add(DrawingSvgWarningKind::AnimationIgnored, format!("<{name}> is not played (not part of the supported SMIL set: animate, set, animateTransform, animateMotion)."));
            }
        }

        // SMIL animation elements, read from the XML (usvg drops them).
        let mut smil = Vec::new();
        let mut order = 0;
        for e in doc.descendants().filter(|n| n.is_element() && SMIL_ELEMENTS.contains(&n.tag_name().name())) {
            match smil_animation::read(e, &doc, order) {
                Ok(a) => smil.push(a),
                Err(why) => warnings.add(DrawingSvgWarningKind::AnimationIgnored, format!("The <{}>{} is ignored: {why}.", e.tag_name().name(), e.attribute("id").map(|i| format!(" '{i}'")).unwrap_or_default())),
            }
            order += 1;
        }
        // The CSS subset: <style> text, cascaded per element.
        let css_text: String = doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "style").map(|s| s.descendants().filter(|t| t.is_text()).filter_map(|t| t.text()).collect::<String>()).collect::<Vec<_>>().join("\n");
        let sheet = StyleSheet::parse(&css_text, &mut warnings);
        let mut css_targets = Vec::new();
        for e in doc.descendants().filter(|n| n.is_element()) {
            let decls = if sheet.has_animations() || e.attribute("style").map(|s| s.contains("animation")).unwrap_or(false) { sheet.computed(e) } else { HashMap::new() };
            if decls.contains_key("animation") || decls.contains_key("animation-name") {
                css_targets.push((e.id(), decls));
            }
        }

        // Every target needs an id: the crate gives one to those without.
        // Every target needs an id: the crate gives one to those without. A target that is a
        // shape or an image also gets isolation="isolate" (no visible change: nothing inside it
        // blends), which makes usvg give it a group of its OWN - where its transform and opacity
        // live, so that animations can replace them; the scene drops that isolation again.
        let existing: std::collections::HashSet<&str> = doc.descendants().filter_map(|n| n.attribute("id")).collect();
        let mut ids: HashMap<roxmltree::NodeId, String> = HashMap::new();
        let mut forced: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut inserts: Vec<(usize, String)> = Vec::new();
        let mut counter = 0;
        let targets: Vec<roxmltree::NodeId> = smil.iter().map(|a| a.target).chain(css_targets.iter().map(|(n, _)| *n)).collect();
        for t in targets {
            if ids.contains_key(&t) {
                continue;
            }
            let node = doc.get_node(t).ok_or("internal: a target vanished")?;
            let mut insert = String::new();
            let id = match node.attribute("id") {
                Some(id) => id.to_string(),
                None => {
                    let mut id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    while existing.contains(id.as_str()) {
                        counter += 1;
                        id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    }
                    counter += 1;
                    insert.push_str(&format!(" id=\"{id}\""));
                    id
                }
            };
            // usvg reads `isolation` only from a style attribute (or CSS).
            let shape = matches!(node.tag_name().name(), "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path" | "image");
            let style = node.attributes().find(|a| a.name() == "style" && a.namespace().is_none());
            let declares_isolation = node.attribute("isolation").is_some() || style.as_ref().map(|s| s.value().contains("isolation")).unwrap_or(false);
            if shape && !declares_isolation {
                match &style {
                    Some(s) => inserts.push((s.range_value().start, "isolation:isolate;".to_string())),
                    None => insert.push_str(" style=\"isolation:isolate\""),
                }
                forced.insert(id.clone());
            }
            if !insert.is_empty() {
                inserts.push((qualified_name_end(svg_markup, node.range().start), insert));
            }
            ids.insert(t, id);
        }
        // Inherited properties done as browsers do them: an animated colour, opacity of fill or
        // stroke, stroke value or visibility on an element reaches the elements inside it that
        // do NOT set that property themselves. Every descendant of a target that sets one of
        // them gets an id (when it has none) so that the scene can stop the value there.
        let mut blockers: Vec<(String, Vec<AnimAttr>)> = Vec::new();
        let mut looked_at: std::collections::HashSet<roxmltree::NodeId> = std::collections::HashSet::new();
        let target_nodes: Vec<roxmltree::NodeId> = ids.keys().copied().collect();
        for t in target_nodes {
            let Some(node) = doc.get_node(t) else { continue };
            for d in node.descendants().skip(1).filter(|n| n.is_element()) {
                if !looked_at.insert(d.id()) {
                    continue;
                }
                let own = sheet.specified_inherited(d);
                if own.is_empty() {
                    continue;
                }
                let id = match (ids.get(&d.id()), d.attribute("id")) {
                    (Some(id), _) => id.clone(),
                    (None, Some(id)) => id.to_string(),
                    (None, None) => {
                        let mut id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                        while existing.contains(id.as_str()) {
                            counter += 1;
                            id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                        }
                        counter += 1;
                        inserts.push((qualified_name_end(svg_markup, d.range().start), format!(" id=\"{id}\"")));
                        ids.insert(d.id(), id.clone());
                        id
                    }
                };
                blockers.push((id, own));
            }
        }
        // Non-scaling strokes (vector-effect="non-scaling-stroke"): usvg drops the property, so
        // each such shape is found by its id (one is given where there is none) and the scene
        // marks its stroke fixed in the drawing's units.
        let mut non_scaling: std::collections::HashSet<String> = std::collections::HashSet::new();
        for e in doc.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "path")) {
            if !options.non_scaling_strokes || !sheet.non_scaling_stroke(e) {
                continue;
            }
            let id = match (ids.get(&e.id()), e.attribute("id")) {
                (Some(id), _) => id.clone(),
                (None, Some(id)) => id.to_string(),
                (None, None) => {
                    let mut id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    while existing.contains(id.as_str()) {
                        counter += 1;
                        id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    }
                    counter += 1;
                    inserts.push((qualified_name_end(svg_markup, e.range().start), format!(" id=\"{id}\"")));
                    ids.insert(e.id(), id.clone());
                    id
                }
            };
            non_scaling.insert(id);
        }
        // Text and image elements without an id get one, so that the element tree can ask the
        // drawing's scene for a text's laid-out box and an embedded picture's size by it.
        let mut leaf_ids: HashMap<roxmltree::NodeId, String> = HashMap::new();
        for e in doc.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "text" | "image")) {
            let id = match (ids.get(&e.id()), e.attribute("id")) {
                (Some(id), _) => id.clone(),
                (None, Some(id)) => id.to_string(),
                (None, None) => {
                    let mut id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    while existing.contains(id.as_str()) {
                        counter += 1;
                        id = format!("{SYNTHETIC_ID_PREFIX}{counter}");
                    }
                    counter += 1;
                    inserts.push((qualified_name_end(svg_markup, e.range().start), format!(" id=\"{id}\"")));
                    ids.insert(e.id(), id.clone());
                    id
                }
            };
            leaf_ids.insert(e.id(), id);
        }
        // The ids usvg clears: every id inside content a <use> instances, the <use>d element's
        // own included. An animation that targets one cannot be played - say so by name.
        let used: std::collections::HashSet<&str> = doc
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "use")
            .filter_map(|u| u.attribute(("http://www.w3.org/1999/xlink", "href")).or_else(|| u.attribute("href")))
            .filter_map(|h| h.trim().strip_prefix('#'))
            .collect();
        let inside_use = |n: roxmltree::Node| n.ancestors().filter(|a| a.is_element()).any(|a| a.attribute("id").map(|i| used.contains(i)).unwrap_or(false));
        let mut prepared = svg_markup.to_string();
        inserts.sort_by(|a, b| b.0.cmp(&a.0));
        for (at, text) in &inserts {
            prepared.insert_str(*at, text);
        }

        // Made before the options that borrow it (usvg calls it while it parses).
        let resolver = ExternalResolver::new(&options.external_documents, svg_external_documents::image_sizes(&doc));
        let mut opt = usvg::Options { dpi: options.dpi, style_sheet: options.style_sheet.clone(), ..usvg::Options::default() };
        // Fonts: only those the application supplied, loaded from their bytes. Every generic
        // family and the default family are the application's family, so text that names a
        // family the supplied fonts lack is drawn in it (no system font is ever used).
        let mut font_families: Vec<String> = Vec::new();
        if !options.fonts.is_empty() {
            let mut db = usvg::fontdb::Database::new();
            // Each face with the position of the supplied font it came from; a face that declares
            // the same family, weight, width and slope as one supplied before it REPLACES that one
            // (C#'s registry rule: the later registration wins), and the warning names both.
            let mut seen: HashMap<(String, u16, String, String), (usvg::fontdb::ID, usize)> = HashMap::new();
            for (position, f) in options.fonts.iter().enumerate() {
                let before: std::collections::HashSet<usvg::fontdb::ID> = db.faces().map(|face| face.id).collect();
                db.load_font_data(f.as_ref().clone());
                // A font known by another name (C#'s family override): its faces carry that name only.
                if let Some(name) = options.font_families.get(position).and_then(|n| n.as_deref()).map(str::trim).filter(|n| !n.is_empty()) {
                    let faces: Vec<usvg::fontdb::FaceInfo> = db.faces().filter(|face| !before.contains(&face.id)).cloned().collect();
                    for mut face in faces {
                        db.remove_face(face.id);
                        face.families = vec![(name.to_string(), usvg::fontdb::Language::English_UnitedStates)];
                        db.push_face_info(face);
                    }
                }
                let added: Vec<(usvg::fontdb::ID, (String, u16, String, String))> = db
                    .faces()
                    .filter(|face| !before.contains(&face.id))
                    .filter_map(|face| face.families.first().map(|(family, _)| (face.id, (family.clone(), face.weight.0, format!("{:?}", face.stretch), format!("{:?}", face.style)))))
                    .collect();
                for (id, key) in added {
                    if let Some((earlier, earlier_position)) = seen.insert(key.clone(), (id, position)) {
                        db.remove_face(earlier);
                        warnings.add(DrawingSvgWarningKind::FontReplaced, format!("The font supplied at position {position} declares the same family ('{}'), weight ({}), width and slope as the one at position {earlier_position}, and replaces it: text in that face is drawn with the later font.", key.0, key.1));
                    }
                }
            }
            for face in db.faces() {
                for (name, _) in &face.families {
                    if !font_families.contains(name) {
                        font_families.push(name.clone());
                    }
                }
            }
            if db.is_empty() {
                warnings.add(DrawingSvgWarningKind::NoFontsRegistered, "None of the supplied fonts could be read (they are not TrueType / OpenType data), so text is not drawn. Pass the bytes of .ttf / .otf files.");
            }
            let family = options.font_family.clone().or_else(|| font_families.first().cloned()).unwrap_or_default();
            db.set_serif_family(family.clone());
            db.set_sans_serif_family(family.clone());
            db.set_monospace_family(family.clone());
            db.set_cursive_family(family.clone());
            db.set_fantasy_family(family.clone());
            opt.font_family = family;
            opt.fontdb = Arc::new(db);
        }
        if let Some(size) = usvg::Size::from_wh(options.default_width, options.default_height) {
            opt.default_size = size;
        }
        // External hrefs are never fetched. One that names a separate document the application
        // supplied (DrawingSvgOptions::external_documents) is parsed into that document's tree -
        // drawn as a data: URL SVG picture is - and its own hrefs are looked up the same way. Any
        // other gets a stand-in (a PNG header of the element's own width and height, so usvg keeps
        // the node and its aspect) carrying the href, which the scene turns back into
        // SvgImageSource::Href.
        opt.image_href_resolver.resolve_string = Box::new(|href: &str, o: &usvg::Options| resolver.resolve(0, &[0], href, o));
        // data: URLs as usvg resolves them, an SVG document among them prepared so that the images
        // inside it are clipped to their own elements' boxes.
        opt.image_href_resolver.resolve_data = Box::new(|mime: &str, data: Arc<Vec<u8>>, o: &usvg::Options| resolver.resolve_data(mime, data, o));
        let parsed = usvg::Tree::from_str(&prepared, &opt);
        for (kind, message) in resolver.take_warnings() {
            warnings.add(kind, message);
        }
        let tree = parsed.map_err(|e| format!("The SVG could not be loaded as a drawing ({e}); check that it is a valid SVG document with a size."))?;
        let prepared_doc = parse_xml(&prepared)?;
        let mut scene = SceneBuilder::new(&mut warnings).with_non_scaling_strokes(non_scaling).with_blend_modes(options.mix_blend_modes).with_nested_image_rects(resolver.take_image_rects()).build(&tree, &prepared_doc, &forced);
        for (id, own) in blockers {
            if let Some(p) = scene.part_index.get(&id).copied() {
                for o in scene.parts[p].owners.clone() {
                    scene.own_style.entry(o).or_default().extend(own.iter().copied());
                }
            }
        }
        if !options.fonts.is_empty() {
            let mut missing: Vec<String> = Vec::new();
            find_missing_families(tree.root(), &font_families, &mut missing);
            for family in missing {
                warnings.add(DrawingSvgWarningKind::FontSubstituted, format!("The document's text names the font family '{family}', which the supplied fonts do not have: it is drawn in '{}'. Supply that font, or set DrawingSvgOptions::font_family.", opt.font_family));
            }
        }

        let mut animations = SvgAnimations::default();
        for a in smil {
            let id = ids[&a.target].clone();
            if scene.part(&id).is_none() {
                if doc.get_node(a.target).map(inside_use).unwrap_or(false) {
                    let name = if a.own_id.is_empty() { String::new() } else { format!(" '{}'", a.own_id) };
                    warnings.add(DrawingSvgWarningKind::AnimationTargetInsideUse, format!("The <{}>{name} animating {:?} of '{}' is not played: '{}' is inside content a <use> instances, and those ids are cleared when the document is loaded. Give the <use> element an id of its own and animate that.", a.element, a.attr, id, id));
                    continue;
                }
                warnings.add(DrawingSvgWarningKind::AnimationIgnored, format!("An <{}> targets '{}', which is not drawn (inside <defs>, display:none, or the root <svg>): ignored.", a.element, if id.starts_with(SYNTHETIC_ID_PREFIX) { "an element without an id" } else { id.as_str() }));
                continue;
            }
            if !a.ignored_times.is_empty() {
                warnings.add(DrawingSvgWarningKind::AnimationIgnored, format!("An <{}> on '{}' has begin / end entries that are not time-based ({}): they are ignored, the time-based ones are played.", a.element, id, a.ignored_times.join("; ")));
            }
            if a.calc == smil_animation::CalcMode::Linear && a.motion_path.is_some() && a.key_times.is_none() {
                warnings.add(DrawingSvgWarningKind::AnimationApproximated, "animateMotion along a path with calcMode=\"linear\" and no keyPoints is played paced (an even speed along the path).");
            }
            animations.smil.push((id, a));
        }
        for (node, decls) in css_targets {
            let id = ids[&node].clone();
            if scene.part(&id).is_none() {
                if doc.get_node(node).map(inside_use).unwrap_or(false) {
                    let names = decls.get("animation-name").or_else(|| decls.get("animation")).cloned().unwrap_or_default();
                    warnings.add(DrawingSvgWarningKind::AnimationTargetInsideUse, format!("The CSS animation '{}' on '{id}' is not played: '{id}' is inside content a <use> instances, and those ids are cleared when the document is loaded. Give the <use> element an id of its own and animate that.", names.trim()));
                    continue;
                }
                warnings.add(DrawingSvgWarningKind::AnimationIgnored, format!("A CSS animation targets '{id}', which is not drawn: ignored."));
                continue;
            }
            animations.css.extend(css_animation::element_animations(&id, &decls, &sheet, &mut warnings));
        }
        // The element tree (C#'s node tree), from the document as written; text boxes and
        // embedded pictures' sizes from the scene.
        let elements = {
            let scene = &scene;
            let leaf = |e: roxmltree::Node| -> Option<LeafFacts> {
                let id = leaf_ids.get(&e.id())?;
                match e.tag_name().name() {
                    "text" => Some(LeafFacts::Text(scene.text_boxes.get(id).copied())),
                    _ => {
                        // A nested SVG document: the mirrored library places it as it places a picture - its
                        // own size fitted into the element's box by preserveAspectRatio - except a SEPARATE
                        // document whose root states no size of its own (width and height 100%, or absent),
                        // which it shows in the element's whole box (unless preserveAspectRatio is none, which
                        // fills the box either way). A data: URL document is always placed by its size.
                        if let Some(size) = scene.nested_sizes.get(id) {
                            let href = e.attribute("href").or_else(|| e.attribute(("http://www.w3.org/1999/xlink", "href"))).unwrap_or_default();
                            let separate = options.external_documents.target(0, href).and_then(|n| options.external_documents.text(n));
                            let aligned = e.attribute("preserveAspectRatio").and_then(|v| v.parse::<svgtypes::AspectRatio>().ok()).is_none_or(|a| a.align != svgtypes::Align::None);
                            if aligned && separate.is_some_and(svg_external_documents::has_implicit_size) {
                                return Some(LeafFacts::NestedDocument);
                            }
                            return Some(LeafFacts::Image(Some(*size)));
                        }
                        let mut stack = scene.find_nodes(id);
                        while let Some(i) = stack.pop() {
                            match &scene.nodes()[i].kind {
                                SvgNodeKind::Image(img) => {
                                    return Some(LeafFacts::Image(match img.source {
                                        SvgImageSource::Encoded { .. } => Some(img.size),
                                        SvgImageSource::Href(_) => None,
                                    }));
                                }
                                SvgNodeKind::Group(g) => stack.extend(g.children.iter().rev().copied()),
                                SvgNodeKind::Path(_) => {}
                            }
                        }
                        Some(LeafFacts::Image(None))
                    }
                }
            };
            svg_element_tree::build(&doc, &sheet, f64::from(options.dpi), &leaf)
        };
        Ok(DrawingSvg { scene, elements, animations, warnings: warnings.items, declares_size, drawn_bounds: OnceLock::new() })
    }

    /// Loads a document from UTF-8 bytes (C# `Load(Stream)`; compressed `.svgz` is not
    /// supported - decompress first).
    pub fn load(bytes: &[u8], options: &DrawingSvgOptions) -> Result<DrawingSvg, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "The SVG bytes are not UTF-8 text (a compressed .svgz must be decompressed first).".to_string())?;
        DrawingSvg::from_svg(text, options)
    }

    /// The document's elements as the mirrored C# library's scene compiles them - its node tree
    /// (kinds, ids, links, transforms, bounds; see [`SvgElementTree`]).
    pub fn element_tree(&self) -> &SvgElementTree {
        &self.elements
    }

    /// The scene: the document resolved for drawing (see [`SvgScene`]).
    pub fn scene(&self) -> &SvgScene {
        &self.scene
    }

    /// The document's box in CSS pixels at 96 DPI (C# `Bounds`).
    pub fn bounds(&self) -> RectangleF {
        RectangleF::new(0.0, 0.0, self.scene.size.0 as f32, self.scene.size.1 as f32)
    }

    /// True when the document's root fixes its box itself (Not in C#): a viewBox, or a width and
    /// a height that are not percentages. False when the box was taken from the drawing - no
    /// viewBox, and a width or height missing or in percent: usvg then makes the box run from
    /// (0, 0) to the bottom-right corner of what is drawn (or its default size when that corner
    /// is not below and right of the origin), so a drawing at negative coordinates lies partly or
    /// wholly outside [`bounds`](DrawingSvg::bounds). [`natural_source`](DrawingSvg::natural_source)
    /// is the rectangle to show such a document by.
    pub fn declares_size(&self) -> bool {
        self.declares_size
    }

    /// The box of what the document DRAWS as loaded (Not in C#), in document coordinates: the
    /// scene walked without its own animations and without part overrides, measured by
    /// [`SvgDrawList::drawn_bounds`] (fills by their geometry, strokes by their outline with
    /// width, caps, joins and dashes, images by their box; kept inside clips and mask regions,
    /// grown by a blur's reach; mask content left out). None when nothing is drawn. It can lie
    /// outside [`bounds`](DrawingSvg::bounds) (artwork that bleeds past its edge, or a size-less
    /// document drawn around the origin). Worked out once, on the first call.
    pub fn drawn_bounds(&self) -> Option<RectangleF> {
        *self.drawn_bounds.get_or_init(|| {
            self.walk(None, &[], Affine::IDENTITY).drawn_bounds().map(|r| RectangleF::new(r.x0 as f32, r.y0 as f32, r.width() as f32, r.height() as f32))
        })
    }

    /// The rectangle of the document to fit into a destination, for a document that does NOT
    /// declare its size (Not in C#; the rule of the .NET GameEngine's SVG rasteriser): the
    /// [`drawn_bounds`](DrawingSvg::drawn_bounds) joined with the origin (0, 0). So a drawing
    /// entirely at negative coordinates is pulled whole into view, one that straddles the origin
    /// (a symbol drawn centred on (0, 0)) is kept whole, and one offset to the positive side
    /// stays where the document puts it (its box still starts at the origin). None when the
    /// document declares its size ([`declares_size`](DrawingSvg::declares_size): its own box is
    /// the one to show, as a browser shows it) or draws nothing. Hand it to a shape with
    /// `shape.source = svg.natural_source();` ([`DrawingSvgShape::source`](crate::svg::DrawingSvgShape::source)).
    pub fn natural_source(&self) -> Option<RectangleF> {
        if self.declares_size {
            return None;
        }
        let b = self.drawn_bounds()?;
        let (x0, y0) = (b.x.min(0.0), b.y.min(0.0));
        let (x1, y1) = (b.right().max(0.0), b.bottom().max(0.0));
        Some(RectangleF::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// The rectangle a picture of the whole document shows (Not in C#):
    /// [`natural_source`](DrawingSvg::natural_source) when there is one, otherwise
    /// [`bounds`](DrawingSvg::bounds). Its width and height give the aspect of a texture the
    /// document is drawn into.
    pub fn natural_bounds(&self) -> RectangleF {
        self.natural_source().unwrap_or_else(|| self.bounds())
    }

    /// What is not drawn or not played as written, deduplicated (C# `Warnings`).
    pub fn warnings(&self) -> &[DrawingSvgWarning] {
        &self.warnings
    }

    /// The report of ignored and approximated features: the same list as
    /// [`warnings`](DrawingSvg::warnings), one line each, "Kind: message".
    pub fn report(&self) -> Vec<String> {
        self.warnings.iter().map(|w| format!("{:?}: {}", w.kind, w.message)).collect()
    }

    /// The document's own animations.
    pub fn animations(&self) -> &SvgAnimations {
        &self.animations
    }

    /// The document time at which every one of its own animations has reached its final state (C#
    /// `DrawingSvg.AnimationDuration`): None when one never does (an indefinite repeat), 0 without animations.
    pub fn animation_duration(&self) -> Option<f64> {
        self.animations().duration()
    }

    /// True when the document animates itself (SMIL or CSS the crate plays).
    pub fn has_animations(&self) -> bool {
        !self.animations.is_empty()
    }

    /// Every part's override from the document's own animations at `time` (seconds of document
    /// time; the caller passes it - from the frame, a timeline, a slider).
    pub fn evaluate_animations(&self, time: f64) -> SvgAnimationFrame {
        self.animations.evaluate(time, &self.scene)
    }

    /// Every part id (C# `GetPartIds`), in document order.
    pub fn get_part_ids(&self) -> Vec<String> {
        self.scene.parts.iter().map(|p| p.id.clone()).collect()
    }

    /// True when the id names a drawn part (C# `HasPart`).
    pub fn has_part(&self, id: &str) -> bool {
        self.scene.part(id).is_some()
    }

    /// A fresh override for every part, in [`SvgScene::parts`] order.
    pub fn new_parts(&self) -> Vec<DrawingSvgPart> {
        self.scene.parts.iter().map(|p| DrawingSvgPart::new(&p.id, p.document_bounds)).collect()
    }

    /// Walks the scene at document coordinates mapped by `root`, with the document's own
    /// animation `frame` (None: as loaded) and program-driven `parts` (from
    /// [`new_parts`](DrawingSvg::new_parts); empty: none) - the low-level door
    /// [`DrawingSvgShape`](crate::svg::DrawingSvgShape) uses.
    pub fn walk(&self, frame: Option<&SvgAnimationFrame>, parts: &[DrawingSvgPart], root: Affine) -> SvgDrawList {
        Walker::walk(&self.scene, frame, parts, root)
    }
}
