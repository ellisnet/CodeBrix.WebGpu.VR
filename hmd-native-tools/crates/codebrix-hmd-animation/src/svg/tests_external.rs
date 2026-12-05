//! Host tests: separate SVG documents named by `<image href="...svg">` (SvgExternalDocuments) -
//! drawn exactly as the same document embedded as a `data:` URL, their own hrefs looked up in their
//! own links, cycles cut, nesting and parsing bounded, and what is missing reported by its href.

use kurbo::Affine;

use crate::svg::*;

/// The nested document of these tests: a 10 x 10 viewBox, a green square and a red ring that
/// reaches past the viewBox.
const BADGE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><rect x="2" y="2" width="6" height="6" fill="#00ff00"/><circle cx="5" cy="5" r="9" fill="none" stroke="#ff0000" stroke-width="2"/></svg>"##;

fn page(href: &str) -> String {
    format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100"><image id="pic" x="100" y="0" width="200" height="100" href="{href}"/></svg>"##)
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            out.push(if k <= c.len() { A[((n >> (18 - 6 * k)) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn load(markup: &str, documents: SvgExternalDocuments) -> DrawingSvg {
    DrawingSvg::from_svg(markup, &DrawingSvgOptions { external_documents: documents, ..DrawingSvgOptions::default() }).expect("the document loads")
}

fn messages(svg: &DrawingSvg, kind: DrawingSvgWarningKind) -> Vec<String> {
    svg.warnings().iter().filter(|w| w.kind == kind).map(|w| w.message.clone()).collect()
}

#[test]
fn a_supplied_separate_document_draws_exactly_as_the_same_document_as_a_data_url() {
    //Arrange
    let inline = DrawingSvg::from_svg(&page(&format!("data:image/svg+xml;base64,{}", base64(BADGE.as_bytes()))), &DrawingSvgOptions::default()).unwrap();
    //Act
    let external = load(&page("badge.svg"), SvgExternalDocuments::with_document("badge.svg", BADGE).unwrap());
    //Assert
    assert!(external.warnings().is_empty(), "{:?}", external.warnings());
    assert_eq!(external.walk(None, &[], Affine::IDENTITY), inline.walk(None, &[], Affine::IDENTITY), "the same draw commands, placed and clipped alike");
    assert!(external.walk(None, &[], Affine::IDENTITY).commands.len() > 2);
    assert_eq!(external.drawn_bounds(), inline.drawn_bounds());
    let tree = external.element_tree();
    let node = &tree.nodes()[tree.find("pic").unwrap()];
    assert!(node.renderable);
    let b = node.geometry_bounds.unwrap();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (150.0, 0.0, 250.0, 100.0), "its own size placed by preserveAspectRatio, as for a data: URL");
}

#[test]
fn a_separate_document_that_is_not_supplied_is_reported_by_its_href_and_not_drawn() {
    //Arrange
    let markup = page("art/missing.svg#frame");
    //Act
    let svg = load(&markup, SvgExternalDocuments::new());
    //Assert
    let needs = messages(&svg, DrawingSvgWarningKind::ImageNeedsPixels);
    assert_eq!(needs.len(), 1, "{needs:?}");
    assert!(needs[0].contains("'art/missing.svg#frame'") && needs[0].contains("separate SVG document") && needs[0].contains("not supplied"), "{}", needs[0]);
    let tree = svg.element_tree();
    assert!(!tree.nodes()[tree.find("pic").unwrap()].renderable);
    // A raster file keeps the picture message.
    let png = load(&page("photo.png"), SvgExternalDocuments::new());
    assert!(messages(&png, DrawingSvgWarningKind::ImageNeedsPixels)[0].contains("external picture 'photo.png'"));
}

#[test]
fn a_separate_documents_own_hrefs_are_looked_up_in_its_own_links() {
    //Arrange: the page names "parts/frame.svg"; that document names "badge.svg" - relative to
    // itself, so a different document than the page's own "badge.svg" would be.
    let frame = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10" viewBox="0 0 20 10"><rect width="20" height="10" fill="#0000ff"/><image x="0" y="0" width="10" height="10" href="badge.svg"/></svg>"##;
    let mut set = SvgExternalDocuments::new();
    let f = set.insert("parts/frame.svg", frame).unwrap();
    let b = set.add_document(BADGE).unwrap();
    set.link(f, "badge.svg", b).unwrap();
    //Act
    let svg = load(&page("parts/frame.svg"), set.clone());
    let without_link = {
        let mut s = SvgExternalDocuments::new();
        s.insert("parts/frame.svg", frame).unwrap();
        load(&page("parts/frame.svg"), s)
    };
    //Assert
    assert!(svg.warnings().is_empty(), "{:?}", svg.warnings());
    let colours = |d: &DrawingSvg| d.walk(None, &[], Affine::IDENTITY).commands.len();
    assert!(colours(&svg) > colours(&without_link), "the badge inside the frame is drawn");
    let missing = messages(&without_link, DrawingSvgWarningKind::ImageNeedsPixels);
    assert!(missing.iter().any(|m| m.contains("'badge.svg'")), "{missing:?}");
    // The page itself has no link for "badge.svg": the frame's link is the frame's alone.
    assert_eq!(set.target(0, "badge.svg"), None);
    assert_eq!(set.target(f, "badge.svg"), Some(b));
}

#[test]
fn a_reference_back_into_its_own_documents_is_cut_and_reported() {
    //Arrange: the page names a.svg, a.svg names b.svg, b.svg names a.svg again and the page (0).
    let a = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#00ff00"/><image width="5" height="5" href="b.svg"/></svg>"##;
    let b = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#0000ff"/><image width="5" height="5" href="a.svg"/><image width="5" height="5" href="../page.svg"/></svg>"##;
    let mut set = SvgExternalDocuments::new();
    let na = set.insert("a.svg", a).unwrap();
    let nb = set.add_document(b).unwrap();
    set.link(na, "b.svg", nb).unwrap();
    set.link(nb, "a.svg", na).unwrap();
    set.link(nb, "../page.svg", 0).unwrap();
    //Act
    let svg = load(&page("a.svg"), set);
    //Assert
    let cut = messages(&svg, DrawingSvgWarningKind::NestedSvgImageNotDrawn);
    assert!(cut.iter().any(|m| m.contains("'a.svg'") && m.contains("drawn inside")), "{cut:?}");
    assert!(cut.iter().any(|m| m.contains("'../page.svg'")), "{cut:?}");
    assert!(messages(&svg, DrawingSvgWarningKind::ImageNeedsPixels).is_empty());
    // a.svg and b.svg themselves are drawn: two filled squares at least.
    assert!(svg.walk(None, &[], Affine::IDENTITY).commands.len() >= 2);
}

#[test]
fn nesting_deeper_than_the_limit_is_cut_and_reported() {
    //Arrange: 20 documents, each naming the next.
    let mut set = SvgExternalDocuments::new();
    let doc = |k: usize| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#00ff00"/><image width="9" height="9" href="d{}.svg"/></svg>"##, k + 1);
    let first = set.insert("d1.svg", &doc(1)).unwrap();
    let mut previous = first;
    for k in 2..=20 {
        let n = set.add_document(&doc(k)).unwrap();
        set.link(previous, &format!("d{k}.svg"), n).unwrap();
        previous = n;
    }
    //Act
    let svg = load(&page("d1.svg"), set);
    //Assert
    let cut = messages(&svg, DrawingSvgWarningKind::NestedSvgImageNotDrawn);
    assert_eq!(cut.len(), 1, "{cut:?}");
    assert!(cut[0].contains(&format!("'d{}.svg'", MAX_EXTERNAL_DEPTH + 1)) && cut[0].contains("more than 16"), "{}", cut[0]);
}

#[test]
fn documents_that_name_each_other_many_times_over_stop_at_the_parse_limit() {
    //Arrange: diamonds - p(k) names l(k) and r(k), both of which name p(k + 1) - so p(k + 1) is
    // reached along 2^k different chains of documents, each parsed on its own (a document placed
    // twice from the SAME place is parsed once: the same href twice would not multiply anything).
    let mut set = SvgExternalDocuments::new();
    let two = |a: &str, b: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><image width="5" height="5" href="{a}"/><image x="5" width="5" height="5" href="{b}"/></svg>"##);
    let mut p = set.insert("p1.svg", &two("l1.svg", "r1.svg")).unwrap();
    for k in 1..=8 {
        let l = set.add_document(&two(&format!("p{}.svg", k + 1), "none.png")).unwrap();
        let r = set.add_document(&two(&format!("p{}.svg", k + 1), "none.png")).unwrap();
        let next = set.add_document(&two(&format!("l{}.svg", k + 1), &format!("r{}.svg", k + 1))).unwrap();
        set.link(p, &format!("l{k}.svg"), l).unwrap();
        set.link(p, &format!("r{k}.svg"), r).unwrap();
        set.link(l, &format!("p{}.svg", k + 1), next).unwrap();
        set.link(r, &format!("p{}.svg", k + 1), next).unwrap();
        p = next;
    }
    //Act
    let svg = load(&page("p1.svg"), set);
    //Assert
    let cut = messages(&svg, DrawingSvgWarningKind::NestedSvgImageNotDrawn);
    assert!(cut.iter().any(|m| m.contains(&format!("{MAX_EXTERNAL_PARSES} times"))), "{cut:?}");
}

#[test]
fn a_separate_document_that_cannot_be_read_is_reported_with_the_reason() {
    //Arrange
    let set = SvgExternalDocuments::with_document("broken.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect").unwrap();
    //Act
    let svg = load(&page("broken.svg"), set);
    //Assert
    let cut = messages(&svg, DrawingSvgWarningKind::NestedSvgImageNotDrawn);
    assert!(cut.len() == 1 && cut[0].contains("'broken.svg'") && cut[0].contains("could not be read"), "{cut:?}");
}

#[test]
fn a_set_refuses_links_it_cannot_hold() {
    //Arrange
    let mut set = SvgExternalDocuments::new();
    let one = set.insert("one.svg", BADGE).unwrap();
    //Act / Assert
    assert!(set.link(0, "two.svg", 2).is_err(), "no document 2");
    assert!(set.link(3, "one.svg", one).is_err(), "no document 3");
    assert!(set.link(0, "", one).is_err(), "an empty href");
    assert!(set.link(0, "one.svg", one).unwrap_err().contains("already"), "an href names one document");
    assert!(set.insert("one.svg", BADGE).is_err());
    assert_eq!(set.len(), 1, "a refused insert adds no document");
    assert_eq!(set.text(1), Some(BADGE));
    assert_eq!(set.text(0), None, "document 0 is the loaded document, not held");
    assert_eq!(set.links().collect::<Vec<_>>(), vec![(0, "one.svg", 1)]);
    let mut full = SvgExternalDocuments::new();
    for _ in 0..MAX_EXTERNAL_DOCUMENTS {
        full.add_document("<svg/>").unwrap();
    }
    assert!(full.add_document("<svg/>").is_err());
}

#[test]
fn a_separate_document_of_no_stated_size_takes_the_whole_box_and_a_sized_one_its_placed_size() {
    //Arrange: the same square drawing with and without a size of its own, separate and as a data: URL
    let no_size = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#00ff00"/></svg>"##;
    let sized = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10"><rect width="10" height="10" fill="#00ff00"/></svg>"##;
    let mut set = SvgExternalDocuments::new();
    set.insert("unsized.svg", no_size).unwrap();
    set.insert("sized.svg", sized).unwrap();
    let markup = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="400"><image id="u" x="100" y="0" width="200" height="100" href="unsized.svg"/><image id="s" x="100" y="100" width="200" height="100" href="sized.svg"/><image id="d" x="100" y="200" width="200" height="100" href="data:image/svg+xml;base64,{}"/><image id="n" x="100" y="300" width="200" height="100" preserveAspectRatio="none" href="sized.svg"/></svg>"##,
        base64(no_size.as_bytes())
    );
    //Act
    let svg = load(&markup, set);
    //Assert: the mirrored library's boxes (its HasImplicitDocumentSize rule for separate documents)
    let tree = svg.element_tree();
    let bounds = |id: &str| {
        let b = tree.nodes()[tree.find(id).unwrap()].geometry_bounds.unwrap();
        (b.x0, b.y0, b.x1, b.y1)
    };
    assert_eq!(bounds("u"), (100.0, 0.0, 300.0, 100.0), "a separate document of no stated size: the whole box");
    assert_eq!(bounds("s"), (150.0, 100.0, 250.0, 200.0), "a sized one: its size met into the box");
    assert_eq!(bounds("d"), (150.0, 200.0, 250.0, 300.0), "a data: URL document: placed by its size whatever it states");
    assert_eq!(bounds("n"), (100.0, 300.0, 300.0, 400.0), "preserveAspectRatio none: stretched to the box");
}

#[test]
fn an_image_inside_a_separate_document_is_clipped_to_its_own_elements_box() {
    //Arrange: the page shows frame.svg; frame.svg shows the badge (10 x 10, a ring reaching 10 from its
    // centre) in a 20 x 10 box, so the badge sits at x 5..15 and its ring may reach the box's edges.
    let frame = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><image width="20" height="10" href="badge.svg"/></svg>"##;
    let mut set = SvgExternalDocuments::new();
    let f = set.insert("frame.svg", frame).unwrap();
    let b = set.add_document(BADGE).unwrap();
    set.link(f, "badge.svg", b).unwrap();
    let page = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><image width="20" height="10" href="frame.svg"/></svg>"##;
    //Act
    let svg = load(page, set);
    //Assert: cut at the inner element's box (x 0..20), not at the badge's own extent (x 5..15)
    let drawn = svg.drawn_bounds().unwrap();
    assert!(drawn.x < 1.0 && drawn.right() > 19.0, "{drawn:?}");
}

#[test]
fn an_image_inside_a_data_url_document_is_clipped_to_its_own_elements_box() {
    //Arrange: as above, with the frame and the badge both embedded as data: URLs (the badge inside the frame)
    let frame = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><image width="20" height="10" href="data:image/svg+xml;base64,{}"/></svg>"##, base64(BADGE.as_bytes()));
    let page = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><image width="20" height="10" href="data:image/svg+xml;base64,{}"/></svg>"##, base64(frame.as_bytes()));
    //Act
    let svg = load(&page, SvgExternalDocuments::new());
    //Assert: cut at the inner element's box (x 0..20), not at the badge's own extent (x 5..15)
    assert!(svg.warnings().is_empty(), "{:?}", svg.warnings());
    let drawn = svg.drawn_bounds().unwrap();
    assert!(drawn.x < 1.0 && drawn.right() > 19.0, "{drawn:?}");
}

#[test]
fn a_picture_named_inside_a_separate_document_is_keyed_by_that_document() {
    //Arrange: the page and its separate frame both write href="tile.png" (two different files, each relative to
    // the document that writes it); the frame also has an feImage
    let frame = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><defs><filter id="f"><feImage href="tile.png"/></filter></defs><image width="10" height="10" href="tile.png"/><rect x="10" width="10" height="10" filter="url(#f)"/></svg>"##;
    let page = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="10"><image width="10" height="10" href="tile.png"/><image x="20" width="20" height="10" href="parts/frame.svg"/></svg>"##;
    let set = SvgExternalDocuments::with_document("parts/frame.svg", frame).unwrap();
    //Act
    let svg = std::sync::Arc::new(load(page, set));
    let mut shape = DrawingSvgShape::new(svg.clone(), crate::geometry::RectangleF::new(0.0, 0.0, 40.0, 10.0), DrawingSvgAspect::Meet);
    let pixel = crate::images::ImageSource::from_rgba(&[255, 0, 0, 255], 1, 1).unwrap();
    //Assert: the page's own href as written, the frame's under its key; the messages show the hrefs as written
    let key = SvgExternalDocuments::picture_key(1, "tile.png");
    assert_eq!(key, "\u{1}1\u{1}tile.png");
    let requests = shape.image_requests();
    assert!(requests.contains(&SvgImageSource::Href("tile.png".to_string())), "{requests:?}");
    assert!(requests.contains(&SvgImageSource::Href(key.clone())), "{requests:?}");
    assert!(shape.set_image_href(&key, pixel.clone()));
    assert!(shape.set_image_href("tile.png", pixel));
    let needs = messages(&svg, DrawingSvgWarningKind::ImageNeedsPixels);
    assert!(needs.iter().all(|m| !m.contains('\u{1}')) && needs.iter().any(|m| m.contains("'tile.png'")), "{needs:?}");
    assert_eq!(SvgExternalDocuments::picture_key(0, "tile.png"), "tile.png");
}
