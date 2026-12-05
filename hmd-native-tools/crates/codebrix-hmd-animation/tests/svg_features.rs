//! GPU PROOFS OF THE SVG RENDERER'S FEATURES: luminance and alpha masks, nested SVG pictures (a
//! `data:` URL, or a separate document whose text is supplied), `<pattern>` paints and filter
//! effects, each drawn from a small document of this test (or the repository's
//! tests/assets/svg-renderer documents) and checked by its pixels. Images go to
//! $CODEBRIX_HMD_CAPTURES/animation-proofs. Skipped (with SKIPPED printed) on a machine without a
//! Vulkan adapter.

mod support;

use std::sync::Arc;

use codebrix_hmd_animation::svg::{DrawingSvg, DrawingSvgAspect, DrawingSvgOptions, DrawingSvgWarningKind, SvgExternalDocuments};
use codebrix_hmd_animation::vr::description::*;
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_animation::{Color, RectangleF};

/// Renders a document fitted into a `w` x `h` export (transparent outside what it draws): RGBA,
/// straight alpha, sRGB.
fn render(p: &mut support::Proof, svg: &str, w: u32, h: u32, name: &str) -> Vec<u8> {
    let doc = Arc::new(DrawingSvg::from_svg(svg, &DrawingSvgOptions::default()).unwrap());
    let resources = DrawingResources { svgs: vec![doc], ..DrawingResources::default() };
    let mut layer = LayerDescription::new("svg", Color::WHITE);
    layer.elements.push(ElementDescription::new(ElementKind::Svg { document: 0, destination: RectangleF::new(0.0, 0.0, w as f32, h as f32), aspect: DrawingSvgAspect::Meet, view: Default::default() }));
    let d = DrawingDescription { calibration_size: (w, h), background: Color::from_rgba(0, 0, 0, 0), layer_opacity: 255, layers: vec![layer], ..DrawingDescription::default() };
    let mut drawing = Drawing::new(&d, &resources, &FontSet::new()).unwrap();
    let rgba = drawing.export_pixels(&p.gpu, w, h).unwrap();
    p.check_errors();
    std::fs::write(support::proof_dir().join(format!("svg-feature-{name}.png")), support::png::encode_rgba(w, h, &rgba)).expect("the PNG can be written");
    rgba
}

fn px(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * w + x) * 4) as usize;
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

fn warnings(svg: &str) -> Vec<DrawingSvgWarningKind> {
    DrawingSvg::from_svg(svg, &DrawingSvgOptions::default()).unwrap().warnings().iter().map(|w| w.kind).collect()
}

/// A luminance mask keeps what lies under its white, nothing under its black and half under a
/// mid grey (#bcbcbc: sRGB 188 = 0.737 luminance); a `mask-type="alpha"` mask keeps by its
/// content's alpha whatever its colour (a black disc at 0.75 opacity keeps three quarters).
#[test]
fn luminance_masks_keep_by_luminance_and_alpha_masks_by_alpha() {
    let Some(mut p) = support::proof() else { return };
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100">
  <mask id="l"><rect width="50" height="100" fill="white"/><rect x="50" width="50" height="100" fill="black"/><rect x="100" width="50" height="100" fill="#bcbcbc"/></mask>
  <mask id="a" mask-type="alpha"><rect x="150" width="150" height="100" fill="black" fill-opacity="0.75"/></mask>
  <rect width="150" height="100" fill="#ff0000" mask="url(#l)"/>
  <rect x="150" width="150" height="100" fill="#0000ff" mask="url(#a)"/>
</svg>"##;
    assert!(!warnings(svg).contains(&DrawingSvgWarningKind::LuminanceMaskApproximated));
    let rgba = render(&mut p, svg, 300, 100, "masks");
    assert_eq!(px(&rgba, 300, 25, 50), [255, 0, 0, 255], "white keeps all");
    assert_eq!(px(&rgba, 300, 75, 50)[3], 0, "black keeps nothing");
    let grey = px(&rgba, 300, 125, 50)[3] as f32 / 255.0;
    assert!((grey - 0.737).abs() < 0.02, "grey keeps its luminance: {grey}");
    let alpha = px(&rgba, 300, 225, 50);
    assert!((alpha[3] as f32 / 255.0 - 0.75).abs() < 0.02 && alpha[2] >= 253, "an alpha mask keeps by alpha: {alpha:?}");
}

/// An `<image>` whose picture is an SVG document (a data: URL) is drawn as the nested document's
/// vector content, placed by `preserveAspectRatio` and clipped to the element's box.
#[test]
fn a_nested_svg_picture_is_drawn_in_its_box() {
    let Some(mut p) = support::proof() else { return };
    // The nested document: a 10 x 10 viewBox, a green square inside and a red ring that reaches
    // past its viewBox (shown inside the element's box, cut at its edges).
    let nested = "%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='10' viewBox='0 0 10 10'%3E%3Crect x='2' y='2' width='6' height='6' fill='%2300ff00'/%3E%3Ccircle cx='5' cy='5' r='9' fill='none' stroke='%23ff0000' stroke-width='2'/%3E%3C/svg%3E";
    let svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100"><image id="pic" x="100" y="0" width="200" height="100" href="data:image/svg+xml,{nested}"/></svg>"##);
    let w = warnings(&svg);
    assert!(!w.contains(&DrawingSvgWarningKind::NestedSvgImageNotDrawn) && !w.contains(&DrawingSvgWarningKind::ImageNeedsPixels), "{w:?}");
    let rgba = render(&mut p, &svg, 300, 100, "nested-svg");
    // meet: the 10 x 10 document as 100 x 100 in the middle of the 200 x 100 box (x 150..250).
    assert_eq!(px(&rgba, 300, 200, 50), [0, 255, 0, 255], "the green square in the middle");
    assert_eq!(px(&rgba, 300, 50, 50)[3], 0, "nothing left of the box");
    // The ring (radius 90 around (200, 50), 20 wide) shows inside the box past the document's
    // viewBox, e.g. at (115, 50), and is cut at the box's edge.
    let ring = px(&rgba, 300, 115, 50);
    assert!(ring[0] > 200 && ring[1] < 40 && ring[3] == 255, "the ring past the nested viewBox, inside the box: {ring:?}");
    assert_eq!(px(&rgba, 300, 99, 50)[3], 0, "cut at the box's edge");
    // The element tree's box of the image is the document's own size placed by preserveAspectRatio
    // (the 10 x 10 document met into the 200 x 100 box: 100 x 100 in its middle), as the mirrored
    // library compiles a data: URL document.
    let doc = DrawingSvg::from_svg(&svg, &DrawingSvgOptions::default()).unwrap();
    let tree = doc.element_tree();
    let b = tree.nodes()[tree.find("pic").unwrap()].geometry_bounds.unwrap();
    assert_eq!((b.x0, b.y0, b.x1, b.y1), (150.0, 0.0, 250.0, 100.0));
}

/// A `<pattern>` fill repeats its tile from the tile's corner (here a 20 x 20 checkerboard of 10 x
/// 10 cells, user-space units), seamlessly; a pattern whose content is painted with another
/// pattern draws both; a stroke can be painted with a pattern too.
#[test]
fn patterns_repeat_their_tiles_and_nest() {
    let Some(mut p) = support::proof() else { return };
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100">
  <defs>
    <pattern id="checks" width="20" height="20" patternUnits="userSpaceOnUse"><rect width="20" height="20" fill="#0000ff"/><rect width="10" height="10" fill="#ffff00"/><rect x="10" y="10" width="10" height="10" fill="#ffff00"/></pattern>
    <pattern id="inner" width="6" height="6" patternUnits="userSpaceOnUse"><rect width="3" height="3" fill="#ffffff"/></pattern>
    <pattern id="outer" width="40" height="40" patternUnits="userSpaceOnUse"><rect width="40" height="40" fill="#800080"/><circle cx="20" cy="20" r="16" fill="url(#inner)"/></pattern>
  </defs>
  <rect width="100" height="100" fill="url(#checks)"/>
  <rect x="100" width="100" height="100" fill="url(#outer)"/>
  <line x1="210" y1="50" x2="290" y2="50" stroke="url(#checks)" stroke-width="40"/>
</svg>"##;
    assert!(!warnings(svg).contains(&DrawingSvgWarningKind::PatternNotDrawn));
    let rgba = render(&mut p, svg, 300, 100, "patterns");
    let yellow = [255, 255, 0, 255];
    let blue = [0, 0, 255, 255];
    for (x, y, want) in [(5, 5, yellow), (15, 5, blue), (5, 15, blue), (15, 15, yellow), (25, 5, yellow), (85, 95, blue), (95, 95, yellow)] {
        assert_eq!(px(&rgba, 300, x, y), want, "checks at ({x}, {y})");
    }
    // The tile's edges meet without a seam: the pixels either side of x = 20 inside one colour band.
    assert_eq!(px(&rgba, 300, 19, 5), blue);
    assert_eq!(px(&rgba, 300, 20, 5), yellow);
    // The nested pattern: white cells of the inner tile inside the circle, purple around.
    assert_eq!(px(&rgba, 300, 139, 19), [255, 255, 255, 255], "the inner pattern's cell");
    assert_eq!(px(&rgba, 300, 142, 22), [128, 0, 128, 255], "between the inner cells: the outer tile's purple");
    assert_eq!(px(&rgba, 300, 101, 1), [128, 0, 128, 255], "outside the circle");
    // The pattern stroke (the same checks, from the user-space origin).
    assert_eq!(px(&rgba, 300, 215, 35), yellow);
    assert_eq!(px(&rgba, 300, 225, 35), blue);
}

/// FILTERS: a flood inside a primitive subregion, an offset, a colour matrix (red and blue
/// swapped), the filter region's clip, a blur that spreads past its element but stays inside the
/// filter region, and turbulence and lighting that paint (every primitive drawn, none reported).
#[test]
fn filters_draw_their_primitives_inside_their_regions() {
    let Some(mut p) = support::proof() else { return };
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100">
  <defs>
    <filter id="flood" x="0" y="0" width="100" height="100" filterUnits="userSpaceOnUse"><feFlood x="10" y="10" width="30" height="30" flood-color="#00ff00"/></filter>
    <filter id="swap" color-interpolation-filters="sRGB"><feColorMatrix values="0 0 1 0 0  0 1 0 0 0  1 0 0 0 0  0 0 0 1 0"/></filter>
    <filter id="moved" x="-1" y="-1" width="3" height="3"><feOffset dx="20" dy="0"/></filter>
    <filter id="blur" x="0" y="0" width="1.5" height="1"><feGaussianBlur stdDeviation="5"/></filter>
    <filter id="noise" x="0" y="0" width="1" height="1"><feTurbulence baseFrequency="0.05" numOctaves="2" seed="3"/></filter>
    <filter id="lit" x="0" y="0" width="1" height="1"><feDiffuseLighting surfaceScale="4" lighting-color="#ffffff"><feDistantLight azimuth="45" elevation="60"/></feDiffuseLighting></filter>
  </defs>
  <rect x="0" y="0" width="100" height="100" fill="#000000" filter="url(#flood)"/>
  <rect x="110" y="10" width="20" height="20" fill="#ff0000" filter="url(#swap)"/>
  <rect x="110" y="60" width="20" height="20" fill="#ffffff" filter="url(#moved)"/>
  <rect x="200" y="20" width="40" height="60" fill="#ffffff" filter="url(#blur)"/>
  <rect x="300" y="0" width="40" height="40" fill="#ffffff" filter="url(#noise)"/>
  <circle cx="370" cy="70" r="20" fill="#ffffff" filter="url(#lit)"/>
</svg>"##;
    let w = warnings(svg);
    assert!(!w.contains(&DrawingSvgWarningKind::UnsupportedFilterPrimitive), "{w:?}");
    let rgba = render(&mut p, svg, 400, 100, "filters");
    // The flood fills its subregion only (the rectangle itself is replaced by the filter's result).
    assert_eq!(px(&rgba, 400, 25, 25), [0, 255, 0, 255]);
    assert_eq!(px(&rgba, 400, 5, 5)[3], 0, "outside the flood's subregion: transparent");
    assert_eq!(px(&rgba, 400, 60, 60)[3], 0);
    // Red becomes blue.
    assert_eq!(px(&rgba, 400, 120, 20), [0, 0, 255, 255]);
    // Moved 20 to the right.
    assert_eq!(px(&rgba, 400, 120, 70)[3], 0, "the original place is empty");
    assert_eq!(px(&rgba, 400, 140, 70), [255, 255, 255, 255]);
    // The blur spreads to the right (inside the region, x 200..260) but not to the left of x 200.
    let right = px(&rgba, 400, 243, 50)[3];
    assert!(right > 20 && right < 200, "the blur's soft edge: {right}");
    assert_eq!(px(&rgba, 400, 198, 50)[3], 0, "clipped by the filter region");
    assert!(px(&rgba, 400, 205, 50)[3] < 235, "the left edge softened inside the region");
    // Turbulence and lighting paint their regions.
    let noise: Vec<u8> = (0..40).map(|i| px(&rgba, 400, 300 + i, 20)[0]).collect();
    assert!(noise.iter().max().unwrap() - noise.iter().min().unwrap() > 20, "turbulence varies: {noise:?}");
    let lit = px(&rgba, 400, 370, 70);
    assert_eq!(lit[3], 255, "diffuse lighting is opaque");
    assert!(px(&rgba, 400, 356, 56)[0].abs_diff(px(&rgba, 400, 384, 84)[0]) > 10, "the slopes facing towards and away from the light differ");
}

/// Renders a loaded document as [`render`] does.
fn render_doc(p: &mut support::Proof, doc: DrawingSvg, w: u32, h: u32, name: &str) -> Vec<u8> {
    let resources = DrawingResources { svgs: vec![Arc::new(doc)], ..DrawingResources::default() };
    let mut layer = LayerDescription::new("svg", Color::WHITE);
    layer.elements.push(ElementDescription::new(ElementKind::Svg { document: 0, destination: RectangleF::new(0.0, 0.0, w as f32, h as f32), aspect: DrawingSvgAspect::Meet, view: Default::default() }));
    let d = DrawingDescription { calibration_size: (w, h), background: Color::from_rgba(0, 0, 0, 0), layer_opacity: 255, layers: vec![layer], ..DrawingDescription::default() };
    let mut drawing = Drawing::new(&d, &resources, &FontSet::new()).unwrap();
    let rgba = drawing.export_pixels(&p.gpu, w, h).unwrap();
    p.check_errors();
    std::fs::write(support::proof_dir().join(format!("svg-feature-{name}.png")), support::png::encode_rgba(w, h, &rgba)).expect("the PNG can be written");
    rgba
}

/// An `<image>` that names a SEPARATE SVG document whose text the application supplied
/// (`DrawingSvgOptions::external_documents`) is drawn exactly as the same document embedded as a
/// data: URL - every pixel the same - and the separate document's own `<image>` is looked up in its
/// own links (a nested badge inside a nested frame); a document it names that was not supplied is
/// not drawn.
#[test]
fn a_separate_svg_document_draws_as_the_same_document_as_a_data_url() {
    let Some(mut p) = support::proof() else { return };
    let badge = "<svg xmlns='http://www.w3.org/2000/svg' width='10' height='10' viewBox='0 0 10 10'><rect x='2' y='2' width='6' height='6' fill='#00ff00'/><circle cx='5' cy='5' r='9' fill='none' stroke='#ff0000' stroke-width='2'/></svg>";
    let encoded = badge.replace('<', "%3C").replace('>', "%3E").replace('#', "%23");
    let inline = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100"><image id="pic" x="100" y="0" width="200" height="100" href="data:image/svg+xml,{encoded}"/></svg>"##);
    let external = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100"><image id="pic" x="100" y="0" width="200" height="100" href="parts/badge.svg"/></svg>"##;
    let inline_doc = DrawingSvg::from_svg(&inline, &DrawingSvgOptions::default()).unwrap();
    let options = DrawingSvgOptions { external_documents: SvgExternalDocuments::with_document("parts/badge.svg", badge).unwrap(), ..DrawingSvgOptions::default() };
    let external_doc = DrawingSvg::from_svg(external, &options).unwrap();
    assert!(external_doc.warnings().is_empty(), "{:?}", external_doc.warnings());
    let a = render_doc(&mut p, inline_doc, 300, 100, "external-svg-as-data-url");
    let b = render_doc(&mut p, external_doc, 300, 100, "external-svg");
    assert_eq!(px(&b, 300, 200, 50), [0, 255, 0, 255], "the green square in the middle");
    assert_eq!(px(&b, 300, 99, 50)[3], 0, "cut at the box's edge");
    assert!(a == b, "every pixel as the data: URL draws it");
    // A frame document that names the badge by its own href; the page names only the frame.
    let frame = "<svg xmlns='http://www.w3.org/2000/svg' width='20' height='10' viewBox='0 0 20 10'><rect width='20' height='10' fill='#0000ff'/><image x='10' width='10' height='10' href='badge.svg'/><image width='10' height='10' href='gone.svg'/></svg>";
    let page = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100"><image x="0" y="0" width="300" height="100" href="parts/frame.svg"/></svg>"##;
    let mut set = SvgExternalDocuments::new();
    let f = set.insert("parts/frame.svg", frame).unwrap();
    let n = set.add_document(badge).unwrap();
    set.link(f, "badge.svg", n).unwrap();
    let doc = DrawingSvg::from_svg(page, &DrawingSvgOptions { external_documents: set, ..DrawingSvgOptions::default() }).unwrap();
    assert!(doc.warnings().iter().any(|w| w.kind == DrawingSvgWarningKind::ImageNeedsPixels && w.message.contains("'gone.svg'")), "{:?}", doc.warnings());
    let rgba = render_doc(&mut p, doc, 300, 100, "external-svg-nested");
    // The frame (20 x 10) fills the page box: its blue left half, its badge's green square in the right half.
    assert_eq!(px(&rgba, 300, 75, 50), [0, 0, 255, 255], "the frame's blue (the missing document drew nothing)");
    assert_eq!(px(&rgba, 300, 225, 50), [0, 255, 0, 255], "the badge inside the frame");
}
