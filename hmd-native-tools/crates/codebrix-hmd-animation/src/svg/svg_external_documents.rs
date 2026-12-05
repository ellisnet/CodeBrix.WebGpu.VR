//! [`SvgExternalDocuments`]: the TEXTS of the separate SVG documents a document's `<image>` elements
//! name by href (`<image href="badge.svg">`), handed over by the application. The crate reads no
//! file and fetches nothing, so a separate document reaches it only this way; the managed side
//! (C# `DrawingSvg.Load(path)`) reads the files the way the mirrored C# library does and sends their
//! texts (a CBDS SVG document set, cbds-format.md section 7).
//!
//! A document named this way is drawn EXACTLY as a `data:` URL SVG picture is: usvg parses it with
//! the options of a nested document (the same fonts, DPI and default size; usvg's
//! `Tree::from_data_nested` rule), the image's group places it by `preserveAspectRatio` and the
//! element's box clips it. Unlike a `data:` picture - whose own external hrefs usvg ignores - a
//! separate document's OWN hrefs are looked up too, in its own links (an href is relative to the
//! document that writes it, so each document has its own table), which is how the mirrored library
//! recurses: each nested document resolves its references against its own location.
//!
//! LIMITS, and why:
//! * A document never draws a document it is itself drawn inside (a cycle: `a.svg` naming `b.svg`
//!   naming `a.svg` again, or a document naming itself): the mirrored library compares the named
//!   document with the documents being compiled and leaves such an image unrendered. The crate does
//!   the same, and says so (`NestedSvgImageNotDrawn`, naming the href).
//! * Separate documents nest at most [`MAX_EXTERNAL_DEPTH`] deep. The mirrored library has no such
//!   limit (its documents are files, finite, and cycles are cut); a description crosses a process
//!   boundary and may be damaged, so a bound keeps the work of one load bounded whatever it holds.
//! * At most [`MAX_EXTERNAL_PARSES`] separate documents are parsed for one load (a document placed
//!   twice from the same place is parsed once): documents that name each other many times over
//!   could otherwise multiply the work without a cycle.
//! * A set holds at most [`MAX_EXTERNAL_DOCUMENTS`] documents and [`MAX_EXTERNAL_LINKS`] links (the
//!   CBDS reader's limits; the managed side reads no more than that).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use usvg::roxmltree;

use crate::svg::drawing_svg_warning::DrawingSvgWarningKind;
use crate::svg::scene_builder::HREF_MARKER;

/// The most separate documents one set holds.
pub const MAX_EXTERNAL_DOCUMENTS: usize = 256;
/// The most links one set holds.
pub const MAX_EXTERNAL_LINKS: usize = 4096;
/// How deep separate documents nest inside one another (the loaded document's own `<image>`s are
/// level 1).
pub const MAX_EXTERNAL_DEPTH: usize = 16;
/// The most separate documents parsed for one load.
pub const MAX_EXTERNAL_PARSES: usize = 256;

/// The separate documents a document names, and which href of which document names which
/// (Not in C#: the managed side builds it from the files). Document 0 is the loaded document
/// itself (its text is the markup being loaded, not held here); the separate documents are
/// numbered 1, 2, 3 ... in the order they were added. A LINK says that `href` (as written in the
/// `<image>` element) in document `from` names document `to` - which may be 0, the loaded document
/// (a reference back to it).
///
/// A linked document is drawn exactly as the same document embedded as a `data:` URL (the same
/// fonts and options, placed by the element's `preserveAspectRatio`, clipped to the element's box),
/// and its own hrefs are looked up in its own links. NOT drawn, each reported as
/// [`NestedSvgImageNotDrawn`](crate::svg::DrawingSvgWarningKind::NestedSvgImageNotDrawn) naming the
/// href: a document named from inside a document it is itself drawn inside (a cycle - the mirrored
/// library's rule), one nested more than [`MAX_EXTERNAL_DEPTH`] documents deep, one past the
/// [`MAX_EXTERNAL_PARSES`] of a load, one whose text cannot be parsed. A set holds at most
/// [`MAX_EXTERNAL_DOCUMENTS`] documents and [`MAX_EXTERNAL_LINKS`] links.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgExternalDocuments {
    texts: Vec<Arc<str>>,
    links: Vec<(usize, String, usize)>,
}

impl SvgExternalDocuments {
    /// An empty set: no `<image>` names a separate document.
    pub fn new() -> SvgExternalDocuments {
        SvgExternalDocuments::default()
    }

    /// A set of one document that the loaded document names by `href`.
    pub fn with_document(href: &str, text: &str) -> Result<SvgExternalDocuments, String> {
        let mut set = SvgExternalDocuments::new();
        set.insert(href, text)?;
        Ok(set)
    }

    /// Adds a separate document's text; its number (1 for the first) names it in links.
    pub fn add_document(&mut self, text: &str) -> Result<usize, String> {
        if self.texts.len() >= MAX_EXTERNAL_DOCUMENTS {
            return Err(format!("a set holds at most {MAX_EXTERNAL_DOCUMENTS} separate SVG documents"));
        }
        self.texts.push(Arc::from(text));
        Ok(self.texts.len())
    }

    /// Says that `href` in document `from` (0: the loaded document) names document `to` (0 again
    /// for the loaded document). Each document names a document by an href once.
    pub fn link(&mut self, from: usize, href: &str, to: usize) -> Result<(), String> {
        if from > self.texts.len() || to > self.texts.len() {
            return Err(format!("a link from document {from} to document {to}: the set has documents 0 to {}", self.texts.len()));
        }
        if href.is_empty() {
            return Err("a link needs the href that names the document".to_string());
        }
        if self.links.len() >= MAX_EXTERNAL_LINKS {
            return Err(format!("a set holds at most {MAX_EXTERNAL_LINKS} links"));
        }
        if self.target(from, href).is_some() {
            return Err(format!("document {from} already names a document by '{href}'"));
        }
        self.links.push((from, href.to_string(), to));
        Ok(())
    }

    /// Adds a document the loaded document names by `href`: [`add_document`](Self::add_document)
    /// and a link from document 0. Returns the new document's number.
    pub fn insert(&mut self, href: &str, text: &str) -> Result<usize, String> {
        let n = self.add_document(text)?;
        if let Err(e) = self.link(0, href, n) {
            self.texts.pop();
            return Err(e);
        }
        Ok(n)
    }

    /// The number of separate documents.
    pub fn len(&self) -> usize {
        self.texts.len()
    }

    /// True when the set has neither documents nor links.
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty() && self.links.is_empty()
    }

    /// The text of separate document `document` (1 to [`len`](Self::len)).
    pub fn text(&self, document: usize) -> Option<&str> {
        document.checked_sub(1).and_then(|i| self.texts.get(i)).map(|t| &**t)
    }

    /// The document that `href` in document `from` names, if any.
    pub fn target(&self, from: usize, href: &str) -> Option<usize> {
        self.links.iter().find(|(f, h, _)| *f == from && h == href).map(|(_, _, t)| *t)
    }

    /// Every link (from, href, to), in the order they were made.
    pub fn links(&self) -> impl Iterator<Item = (usize, &str, usize)> {
        self.links.iter().map(|(f, h, t)| (*f, h.as_str(), *t))
    }

    /// The key the pixels of an external PICTURE (a raster href, `<image href="photo.png">` or
    /// `<feImage href="photo.png">`) are supplied under
    /// ([`DrawingSvgShape::set_image_href`](crate::svg::DrawingSvgShape::set_image_href), a CBDS
    /// LIMG record): in the loaded document (0), the href as written; in separate document `n`,
    /// U+0001, the number n, U+0001 and the href as written - an href is relative to the document
    /// that writes it, so the same text in two documents can name two pictures (U+0001 cannot
    /// occur in an XML attribute, so no href written in a document looks like such a key).
    pub fn picture_key(document: usize, href: &str) -> String {
        if document == 0 { href.to_string() } else { format!("\u{1}{document}\u{1}{href}") }
    }
}

/// The href as written of a picture key ([`SvgExternalDocuments::picture_key`]), for messages.
pub(crate) fn written_href(key: &str) -> &str {
    match key.strip_prefix('\u{1}').and_then(|rest| rest.split_once('\u{1}')) {
        Some((_, href)) => href,
        None => key,
    }
}

/// True when an href names an SVG document by its path's extension (`.svg`, `.svgz`), the test the
/// mirrored library applies to a file it reads; a fragment or query after the path is ignored.
pub(crate) fn names_svg_document(href: &str) -> bool {
    let path = href.split(['#', '?']).next().unwrap_or(href).to_ascii_lowercase();
    path.ends_with(".svg") || path.ends_with(".svgz")
}

/// True when a document's root states no size of its own: its width and its height are each
/// absent or 100% (the mirrored library's `HasImplicitDocumentSize`, a missing length being 100%
/// there). The mirrored library shows such a SEPARATE document in its `<image>` element's whole
/// box; a text that is not a well-formed document has no such root.
pub(crate) fn has_implicit_size(text: &str) -> bool {
    let Ok(doc) = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() }) else { return false };
    let root = doc.root_element();
    let full = |name: &str| match root.attribute(name) {
        None => true,
        Some(v) => v.parse::<svgtypes::Length>().is_ok_and(|l| l.unit == svgtypes::LengthUnit::Percent && (l.number - 100.0).abs() < 1e-9),
    };
    full("width") && full("height")
}

/// The width and height of each `<image>` element by its href, rounded to whole pixels (1 when
/// unreadable): the size of the stand-in a picture that is not supplied gets, so usvg keeps the
/// image node with its aspect.
pub(crate) fn image_sizes(doc: &roxmltree::Document) -> HashMap<String, (u32, u32)> {
    let mut sizes = HashMap::new();
    for e in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "image") {
        if let Some(h) = e.attribute("href").or_else(|| e.attribute(("http://www.w3.org/1999/xlink", "href"))) {
            let dim = |a: &str| e.attribute(a).and_then(|v| v.trim().trim_end_matches("px").parse::<f64>().ok()).map(|v| v.round().max(1.0) as u32).unwrap_or(1);
            sizes.entry(h.to_string()).or_insert((dim("width"), dim("height")));
        }
    }
    sizes
}

/// A PNG signature and IHDR chunk of `w` x `h` (enough for usvg's size probe), then the marker
/// and the href: what usvg gets for an external picture, so that it keeps the image node and the
/// scene turns it back into `SvgImageSource::Href`.
pub(crate) fn href_stand_in(href: &str, w: u32, h: u32) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b.extend_from_slice(HREF_MARKER);
    b.extend_from_slice(href.as_bytes());
    b
}

/// What the resolver has worked out so far for one load.
#[derive(Default)]
struct ResolverState {
    /// Parsed separate documents by (document, the chain of documents it is drawn inside): the
    /// chain matters because a reference back into it is cut.
    parsed: HashMap<(usize, Vec<usize>), Option<usvg::Tree>>,
    /// How many separate documents were parsed.
    parses: usize,
    /// The stand-in sizes of each separate document's `<image>` elements.
    sizes: HashMap<usize, Arc<HashMap<String, (u32, u32)>>>,
    /// What was found, in the order found.
    warnings: Vec<(DrawingSvgWarningKind, String)>,
    /// The viewports of the separate documents' `<image>` elements by the ids they were parsed with.
    image_rects: HashMap<String, kurbo::Rect>,
    /// The last number given to an `<image>` of a separate document that had no id.
    last_image_id: usize,
}

/// The prefix of the ids given to the `<image>` elements of separate documents that have none, so
/// that the scene can find each one's box (its viewport, which clips the picture it shows).
const NESTED_IMAGE_ID_PREFIX: &str = "codebrix-svg-nested-image-";

/// The end of an element's qualified name, from the `<` that starts it.
fn name_end(text: &str, start: usize) -> usize {
    let bytes = text.as_bytes();
    let mut i = start + 1;
    while i < bytes.len() && !(bytes[i].is_ascii_whitespace() || bytes[i] == b'/' || bytes[i] == b'>') {
        i += 1;
    }
    i
}

/// The options usvg parses a nested SVG picture with (`Tree::from_data_nested`'s field list: the
/// outer document's fonts, DPI, sizes and rendering modes, no style sheet, data: URLs resolved as
/// the outer document resolves them), with `resolve_string` for its external hrefs.
fn nested_options<'a>(opts: &'a usvg::Options, resolve_string: usvg::ImageHrefStringResolverFn<'a>) -> usvg::Options<'a> {
    usvg::Options {
        resources_dir: None,
        dpi: opts.dpi,
        font_size: opts.font_size,
        languages: opts.languages.clone(),
        shape_rendering: opts.shape_rendering,
        text_rendering: opts.text_rendering,
        image_rendering: opts.image_rendering,
        default_size: opts.default_size,
        image_href_resolver: usvg::ImageHrefResolver { resolve_data: Box::new(|mime, data, o| (opts.image_href_resolver.resolve_data)(mime, data, o)), resolve_string },
        fontdb: opts.fontdb.clone(),
        font_resolver: usvg::FontResolver {
            select_font: Box::new(|font, db| (opts.font_resolver.select_font)(font, db)),
            select_fallback: Box::new(|c, used, db| (opts.font_resolver.select_fallback)(c, used, db)),
        },
        max_depth: opts.max_depth,
        ..usvg::Options::default()
    }
}

/// True when bytes start like a PNG, JPEG, GIF or WebP file (usvg's raster formats).
fn is_raster(data: &[u8]) -> bool {
    data.starts_with(&[0x89, b'P', b'N', b'G']) || data.starts_with(&[0xFF, 0xD8, 0xFF]) || data.starts_with(b"GIF8") || (data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP".as_slice()))
}

fn parse_xml(text: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() }).ok()
}

/// usvg's href resolver for one load: an href a document's links name is parsed into the nested
/// document's tree; any other href gets the stand-in of an external picture.
pub(crate) struct ExternalResolver<'d> {
    documents: &'d SvgExternalDocuments,
    /// The loaded document's stand-in sizes.
    root_sizes: HashMap<String, (u32, u32)>,
    state: Mutex<ResolverState>,
}

impl<'d> ExternalResolver<'d> {
    /// A resolver over `documents`, `root_sizes` being the loaded document's [`image_sizes`].
    pub(crate) fn new(documents: &'d SvgExternalDocuments, root_sizes: HashMap<String, (u32, u32)>) -> ExternalResolver<'d> {
        ExternalResolver { documents, root_sizes, state: Mutex::new(ResolverState::default()) }
    }

    /// The warnings raised while resolving, in order; the list is emptied.
    pub(crate) fn take_warnings(&self) -> Vec<(DrawingSvgWarningKind, String)> {
        std::mem::take(&mut self.lock().warnings)
    }

    /// The viewports (x, y, width, height) of the separate documents' `<image>` elements by the ids
    /// they were parsed with: the scene clips the picture of an image inside a nested document to
    /// that element's own box, as it does for the loaded document's images.
    pub(crate) fn take_image_rects(&self) -> HashMap<String, kurbo::Rect> {
        std::mem::take(&mut self.lock().image_rects)
    }

    /// A separate document's text as it is parsed: every `<image>` without an id gets one (usvg
    /// keeps an image's id on the group that places it, which is how the scene finds the element's
    /// box), and every `<image>`'s box is recorded by its id. A text that is not well-formed is
    /// parsed as it is (usvg reports it).
    fn prepare(&self, text: &str) -> String {
        let Some(doc) = parse_xml(text) else { return text.to_string() };
        let existing: std::collections::HashSet<&str> = doc.descendants().filter_map(|n| n.attribute("id")).collect();
        let mut inserts: Vec<(usize, String)> = Vec::new();
        {
            let mut state = self.lock();
            for e in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "image" && n.attribute("id").is_none()) {
                let id = loop {
                    state.last_image_id += 1;
                    let id = format!("{NESTED_IMAGE_ID_PREFIX}{}", state.last_image_id);
                    if !existing.contains(id.as_str()) {
                        break id;
                    }
                };
                inserts.push((name_end(text, e.range().start), format!(" id=\"{id}\"")));
            }
        }
        let mut prepared = text.to_string();
        inserts.sort_by(|a, b| b.0.cmp(&a.0));
        for (at, insert) in &inserts {
            prepared.insert_str(*at, insert);
        }
        if let Some(d) = parse_xml(&prepared) {
            let rects = crate::svg::scene_builder::image_viewports(&d);
            let mut state = self.lock();
            for (id, r) in rects {
                state.image_rects.entry(id).or_insert(r);
            }
        }
        prepared
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ResolverState> {
        // A panic while the lock was held (caught by `DrawingSvg::from_svg`) leaves nothing half
        // written that matters here: the state is a cache and a list.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn warn(&self, kind: DrawingSvgWarningKind, message: String) {
        self.lock().warnings.push((kind, message));
    }

    /// What usvg gets for a `data:` URL: usvg's own answer (the encoded picture), except for an
    /// SVG document, which is parsed as usvg parses one (`Tree::from_data_nested`: a nested
    /// document's options, its own external hrefs ignored - a `data:` document has no location)
    /// after [`prepare`](Self::prepare) has given its `<image>` elements ids and recorded their
    /// boxes, so that an image inside it is clipped to its own element's box like any other.
    pub(crate) fn resolve_data(&self, mime: &str, data: Arc<Vec<u8>>, opts: &usvg::Options) -> Option<usvg::ImageKind> {
        let svg = match mime {
            "image/svg+xml" => true,
            // usvg's rule: plain text that is not a known raster format is tried as SVG
            "text/plain" => !is_raster(&data),
            _ => false,
        };
        // Compressed or non-UTF-8 SVG data goes usvg's own way (and is read as it reads it).
        let text = if svg { std::str::from_utf8(&data).ok() } else { None };
        let Some(text) = text else {
            return (usvg::ImageHrefResolver::default_data_resolver())(mime, data, opts);
        };
        let nested = nested_options(opts, Box::new(|_, _| None));
        usvg::Tree::from_str(&self.prepare(text), &nested).ok().map(usvg::ImageKind::SVG)
    }

    /// What usvg gets for `href` written in document `from`, drawn inside the documents of `chain`
    /// (outermost first; `from` is the last).
    pub(crate) fn resolve(&self, from: usize, chain: &[usize], href: &str, opts: &usvg::Options) -> Option<usvg::ImageKind> {
        let Some(to) = self.documents.target(from, href) else {
            return Some(usvg::ImageKind::PNG(Arc::new(self.stand_in(from, href))));
        };
        if chain.contains(&to) {
            self.warn(DrawingSvgWarningKind::NestedSvgImageNotDrawn, format!("The <image> href '{href}' names a document it is itself drawn inside (a reference back into its own documents): it is not drawn, as the mirrored library leaves such an image out."));
            return None;
        }
        if chain.len() > MAX_EXTERNAL_DEPTH {
            self.warn(DrawingSvgWarningKind::NestedSvgImageNotDrawn, format!("The <image> href '{href}' names a separate document nested more than {MAX_EXTERNAL_DEPTH} documents deep: it is not drawn."));
            return None;
        }
        let mut inner: Vec<usize> = chain.to_vec();
        inner.push(to);
        let key = (to, inner.clone());
        {
            let mut state = self.lock();
            if let Some(tree) = state.parsed.get(&key) {
                return tree.clone().map(usvg::ImageKind::SVG);
            }
            if state.parses >= MAX_EXTERNAL_PARSES {
                drop(state);
                self.warn(DrawingSvgWarningKind::NestedSvgImageNotDrawn, format!("The <image> href '{href}' is not drawn: the separate documents of this document were parsed {MAX_EXTERNAL_PARSES} times already, the most one load parses."));
                return None;
            }
            state.parses += 1;
        }
        // Parsed with the lock released: the nested document's own hrefs come back here.
        let tree = self.parse(to, &inner, href, opts);
        self.lock().parsed.insert(key, tree.clone());
        tree.map(usvg::ImageKind::SVG)
    }

    /// Parses separate document `to` as usvg parses a nested SVG picture (`Tree::from_data_nested`'s
    /// options), except that its own hrefs are resolved through its links.
    fn parse(&self, to: usize, chain: &[usize], href: &str, opts: &usvg::Options) -> Option<usvg::Tree> {
        let text = self.documents.text(to)?;
        let nested = nested_options(opts, Box::new(move |h, o| self.resolve(to, chain, h, o)));
        match usvg::Tree::from_str(&self.prepare(text), &nested) {
            Ok(tree) => Some(tree),
            Err(e) => {
                self.warn(DrawingSvgWarningKind::NestedSvgImageNotDrawn, format!("The separate document the <image> href '{href}' names could not be read ({e}): it is not drawn."));
                None
            }
        }
    }

    /// The stand-in of a picture `href` in document `from` names that is not a supplied document.
    fn stand_in(&self, from: usize, href: &str) -> Vec<u8> {
        let (w, h) = if from == 0 {
            self.root_sizes.get(href).copied()
        } else {
            let sizes = {
                let mut state = self.lock();
                state
                    .sizes
                    .entry(from)
                    .or_insert_with(|| {
                        let text = self.documents.text(from).unwrap_or_default();
                        let parsed = roxmltree::Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() });
                        Arc::new(parsed.map(|d| image_sizes(&d)).unwrap_or_default())
                    })
                    .clone()
            };
            sizes.get(href).copied()
        }
        .unwrap_or((1, 1));
        href_stand_in(&SvgExternalDocuments::picture_key(from, href), w, h)
    }
}
