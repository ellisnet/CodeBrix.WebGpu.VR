//! The element tree (C#'s node tree) against the mirrored library's answers for the same documents:
//! `test_files/element_tree/expected.txt` holds the trees CodeBrix.Imaging.Drawing.NoSkia compiles
//! for the documents beside it, in the line format of [`dump`].

use std::path::PathBuf;
use std::sync::Arc;

use crate::svg::{DrawingSvg, DrawingSvgOptions, SvgElementKind, SvgElementTree};

fn f(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    let s = format!("{r:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".to_string() } else { s }
}

/// The tree in the reference dumper's line format: per node, indented by depth, its kind, tag
/// name, id, link, visible, renderable, geometry and document boxes (left, top, right, bottom;
/// "empty"), own and total transforms (System.Numerics order) and child count.
pub(crate) fn dump(tree: &SvgElementTree) -> String {
    let mut o = String::new();
    for n in tree.nodes() {
        let mut depth = 0;
        let mut p = n.parent;
        while let Some(i) = p {
            depth += 1;
            p = tree.nodes()[i].parent;
        }
        let r = |r: Option<kurbo::Rect>| r.map_or("empty".to_string(), |r| format!("{},{},{},{}", f(r.x0), f(r.y0), f(r.x1), f(r.y1)));
        let m = |a: kurbo::Affine| a.as_coeffs().iter().map(|v| f(*v)).collect::<Vec<_>>().join(",");
        let o_ = |s: &Option<String>| s.clone().unwrap_or_else(|| "(null)".to_string());
        o.push_str(&format!(
            "{}{:?} {} id={} href={} target={} title={} visible={} renderable={} geometry={} document={} transform={} total={} children={}\n",
            "  ".repeat(depth),
            n.kind,
            o_(&n.element_name),
            o_(&n.id),
            o_(&n.href),
            o_(&n.target),
            o_(&n.title),
            if n.visible { "True" } else { "False" },
            if n.renderable { "True" } else { "False" },
            r(n.geometry_bounds),
            r(n.document_bounds),
            m(n.transform),
            m(n.total_transform),
            n.children.len()
        ));
    }
    o
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/svg/test_files/element_tree")
}

fn roboto() -> Option<Arc<Vec<u8>>> {
    let root = match std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts"),
    };
    let path = root.join("Roboto").join("Roboto-Regular.ttf");
    match std::fs::read(&path) {
        Ok(bytes) => Some(Arc::new(bytes)),
        Err(_) if std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS").is_ok() => panic!("CODEBRIX_HMD_ANIMATION_TEST_FONTS is set, but {} cannot be read", path.display()),
        Err(_) => {
            eprintln!("SKIPPED: no test font at {} (set CODEBRIX_HMD_ANIMATION_TEST_FONTS)", path.display());
            None
        }
    }
}

/// The values of a dump line's `name=a,b,c` field.
fn numbers(line: &str, name: &str) -> Vec<f64> {
    let Some(at) = line.find(&format!(" {name}=")) else { return Vec::new() };
    let value = line[at + name.len() + 2..].split(' ').next().unwrap_or("");
    if value == "empty" {
        return Vec::new();
    }
    value.split(',').map(|v| v.parse().unwrap()).collect()
}

/// A dump line without its numbers (what must be equal exactly).
fn words(line: &str) -> String {
    line.split(' ').filter(|w| !["geometry=", "document=", "transform=", "total="].iter().any(|p| w.starts_with(p))).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_tree_equals_the_mirrored_librarys_for_the_test_documents() {
    let Some(font) = roboto() else { return };
    let expected = std::fs::read_to_string(folder().join("expected.txt")).unwrap();
    let mut documents: Vec<(String, Vec<String>)> = Vec::new();
    for line in expected.lines().filter(|l| !l.starts_with('#')) {
        match line.strip_prefix("== ") {
            Some(name) => documents.push((name.to_string(), Vec::new())),
            None => documents.last_mut().unwrap().1.push(line.to_string()),
        }
    }
    assert_eq!(documents.len(), 8);
    for (name, want) in documents {
        let text = std::fs::read_to_string(folder().join(&name)).unwrap();
        let svg = DrawingSvg::from_svg(&text, &DrawingSvgOptions { fonts: vec![font.clone()], ..DrawingSvgOptions::default() }).unwrap();
        let got: Vec<String> = dump(svg.element_tree()).lines().map(str::to_string).collect();
        assert_eq!(got.len(), want.len(), "{name}: node count\n{}", got.join("\n"));
        for (g, w) in got.iter().zip(&want) {
            assert_eq!(words(g), words(w), "{name}");
            // Boxes and transforms to the dump's thousandth (f32 there, f64 here); a text's width
            // as two text engines' advances round up to whole units (within one unit).
            let text = w.trim_start().starts_with("Text ");
            for field in ["geometry", "document", "transform", "total"] {
                let (a, b) = (numbers(g, field), numbers(w, field));
                assert_eq!(a.len(), b.len(), "{name}: {field} of {w}");
                for (k, (x, y)) in a.iter().zip(&b).enumerate() {
                    let tolerance = if text && matches!(field, "geometry" | "document") && k % 2 == 0 { 1.0 } else { 0.002 };
                    assert!((x - y).abs() <= tolerance, "{name}: {field} {x} against {y}\n  got  {g}\n  want {w}");
                }
            }
        }
    }
}

#[test]
fn an_anchor_carries_its_link_and_the_union_of_what_it_wraps() {
    let text = std::fs::read_to_string(folder().join("01-anchor.svg")).unwrap();
    let svg = DrawingSvg::from_svg(&text, &DrawingSvgOptions::default()).unwrap();
    let tree = svg.element_tree();
    let anchor = &tree.nodes()[tree.find("link").unwrap()];
    assert_eq!(anchor.kind, SvgElementKind::Anchor);
    assert_eq!(anchor.href.as_deref(), Some("textedit://file.tex:12"));
    assert_eq!(anchor.title.as_deref(), Some("Go to source"));
    assert_eq!(anchor.target.as_deref(), Some("_blank"));
    let (tri, boxed) = (&tree.nodes()[tree.find("tri").unwrap()], &tree.nodes()[tree.find("box").unwrap()]);
    let union = tri.document_bounds.unwrap().union(boxed.document_bounds.unwrap());
    let a = anchor.document_bounds.unwrap();
    assert!((a.x0 - union.x0).abs() < 1e-9 && (a.y1 - union.y1).abs() < 1e-9);
    assert_eq!(tri.href, None);
    assert_eq!(tree.nodes().iter().map(|n| n.kind).collect::<Vec<_>>(), [SvgElementKind::Fragment, SvgElementKind::Anchor, SvgElementKind::Path, SvgElementKind::Shape]);
}

/// The ids of the nodes a point hits (children before parents).
fn hit_ids(svg: &str, x: f64, y: f64) -> Vec<String> {
    let doc = DrawingSvg::from_svg(svg, &DrawingSvgOptions::default()).unwrap();
    let tree = doc.element_tree();
    tree.hit_test(kurbo::Point::new(x, y)).into_iter().filter_map(|i| tree.nodes()[i].id.clone()).collect()
}

fn topmost_id(svg: &str, x: f64, y: f64) -> Option<String> {
    let doc = DrawingSvg::from_svg(svg, &DrawingSvgOptions::default()).unwrap();
    let tree = doc.element_tree();
    tree.hit_test_topmost(kurbo::Point::new(x, y)).and_then(|i| tree.nodes()[i].id.clone())
}

// The hit-test cases of CodeBrix.SkiaSvg for clips and masks (its HitTestTests: a clip path
// excludes what is outside it; a clip path's own clip-path is honoured; a mask hides what its content does not
// paint, whatever the content's pointer-events), on this repository's own small documents; plus transformed and
// object-bounding-box clips and masks, a clip child's own clip, and pointer-events.

const CLIPPED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
  <defs><clipPath id="c"><circle cx="60" cy="60" r="25"/></clipPath></defs>
  <rect id="back" width="120" height="120" fill="#262"/>
  <rect id="front" width="120" height="120" fill="#c22" clip-path="url(#c)"/>
</svg>"##;

#[test]
fn a_clip_path_keeps_points_outside_it_from_the_clipped_element() {
    assert_eq!(hit_ids(CLIPPED, 60.0, 60.0), ["back", "front"]);
    assert_eq!(hit_ids(CLIPPED, 12.0, 12.0), ["back"]);
    assert_eq!(topmost_id(CLIPPED, 12.0, 12.0).as_deref(), Some("back"));
    assert_eq!(topmost_id(CLIPPED, 60.0, 60.0).as_deref(), Some("front"));
}

#[test]
fn a_clip_paths_own_clip_path_is_honoured() {
    // An empty clip path that is itself clipped: only the referenced geometry clips.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
  <defs><clipPath id="base"><circle cx="60" cy="60" r="25"/></clipPath><clipPath id="ref" clip-path="url(#base)"/></defs>
  <rect id="back" width="120" height="120"/><rect id="front" width="120" height="120" clip-path="url(#ref)"/>
</svg>"##;
    assert!(hit_ids(svg, 60.0, 60.0).contains(&"front".to_string()));
    assert_eq!(hit_ids(svg, 12.0, 12.0), ["back"]);
    // A clip path with geometry AND its own clip-path: the intersection.
    let both = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120">
  <defs><clipPath id="left"><rect width="60" height="120"/></clipPath><clipPath id="disc" clip-path="url(#left)"><circle cx="60" cy="60" r="25"/></clipPath></defs>
  <rect id="front" width="120" height="120" clip-path="url(#disc)"/>
</svg>"##;
    assert_eq!(hit_ids(both, 50.0, 60.0), ["front"]);
    assert!(hit_ids(both, 70.0, 60.0).is_empty(), "inside the disc, outside its own clip");
}

#[test]
fn a_mask_hides_what_its_content_does_not_paint_whatever_the_contents_pointer_events() {
    for pe in ["", r#" pointer-events="none""#] {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40">
  <defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="40" height="40"><rect width="20" height="40" fill="white"{pe}/></mask></defs>
  <rect id="target" width="40" height="40" fill="red" mask="url(#m)"/>
</svg>"##
        );
        assert_eq!(hit_ids(&svg, 10.0, 20.0), ["target"], "{pe}");
        assert!(hit_ids(&svg, 30.0, 20.0).is_empty(), "{pe}");
    }
}

#[test]
fn clips_and_masks_follow_the_elements_transform_and_its_bounding_box() {
    // The group is moved by (100, 0) and scaled 2: the clip (object bounding box: the left half of the group's box) and
    // the mask (its content in object-bounding-box units: the top half) are in the group's own coordinates.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="200">
  <defs>
    <clipPath id="half" clipPathUnits="objectBoundingBox"><rect width="0.5" height="1"/></clipPath>
    <mask id="top" maskContentUnits="objectBoundingBox"><rect width="1" height="0.5" fill="white"/></mask>
  </defs>
  <g id="clipped" transform="translate(100 0) scale(2)" clip-path="url(#half)"><rect id="a" x="0" y="0" width="40" height="40"/></g>
  <g id="masked" transform="translate(100 100)" mask="url(#top)"><rect id="b" width="80" height="80"/></g>
</svg>"##;
    assert_eq!(hit_ids(svg, 120.0, 40.0), ["a"]);
    assert!(hit_ids(svg, 160.0, 40.0).is_empty(), "the right half of the moved, scaled group is clipped");
    assert_eq!(hit_ids(svg, 140.0, 120.0), ["b"]);
    assert!(hit_ids(svg, 140.0, 170.0).is_empty(), "the bottom half of the moved group is masked");
}

#[test]
fn a_clip_childs_own_clip_rule_transform_and_clip_are_honoured() {
    // Two squares in the clip: one even-odd ring (its hole lets nothing through), one moved square cut by its own clip.
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
  <defs>
    <clipPath id="cut"><rect x="0" y="0" width="10" height="10"/></clipPath>
    <clipPath id="c">
      <path clip-rule="evenodd" d="M0 0H60V60H0Z M20 20H40V40H20Z"/>
      <rect transform="translate(100 0)" width="60" height="60" clip-path="url(#cut)"/>
    </clipPath>
  </defs>
  <rect id="r" width="200" height="100" clip-path="url(#c)"/>
</svg>"##;
    assert_eq!(hit_ids(svg, 10.0, 10.0), ["r"]);
    assert!(hit_ids(svg, 30.0, 30.0).is_empty(), "the even-odd hole");
    assert_eq!(hit_ids(svg, 105.0, 5.0), ["r"]);
    assert!(hit_ids(svg, 130.0, 30.0).is_empty(), "outside the moved square's own clip");
}

#[test]
fn pointer_events_decide_which_parts_are_hit() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
  <rect id="none" x="0" y="0" width="40" height="40" pointer-events="none"/>
  <rect id="hollow" x="50" y="0" width="40" height="40" fill="none" stroke="black" stroke-width="4"/>
  <rect id="hollow-fill" x="100" y="0" width="40" height="40" fill="none" pointer-events="fill"/>
  <rect id="hidden" x="150" y="0" width="40" height="40" visibility="hidden"/>
  <rect id="hidden-all" x="150" y="50" width="40" height="40" visibility="hidden" pointer-events="all"/>
</svg>"##;
    assert!(hit_ids(svg, 20.0, 20.0).is_empty());
    assert!(hit_ids(svg, 70.0, 20.0).is_empty(), "an unpainted fill is not hit by default");
    assert_eq!(hit_ids(svg, 51.0, 20.0), ["hollow"], "its stroke is");
    assert_eq!(hit_ids(svg, 120.0, 20.0), ["hollow-fill"], "pointer-events: fill hits the fill area");
    assert!(hit_ids(svg, 170.0, 20.0).is_empty(), "hidden");
    // The mirrored library compiles a hidden element as not renderable: not hit even with pointer-events: all.
    assert!(hit_ids(svg, 170.0, 70.0).is_empty());
}

/// TEXT WIDTHS against the mirrored library's for documents whose texts are split into pieces (test_files/text_widths:
/// the right edges below are what CodeBrix.Imaging.Drawing.NoSkia 1.0.337.798 compiles for them, Roboto registered).
/// The mirrored library measures each PIECE of a text (the characters between two element boundaries) on its own:
/// no kerning across a piece boundary, and each piece's width rounded up to a whole unit (CodeBrix.Imaging's
/// TextMeasurer.GetSize: MathF.Ceiling); the native tree takes the text's box from the drawn layout (usvg: the font's
/// advances, kerning across boundaries where the style does not change) and rounds the whole width up once. So the two
/// agree for a text of one piece (and wherever the pieces' roundings and kerning happen to cancel), and otherwise the
/// mirrored library's box is wider by the kerning lost at the boundaries plus up to one unit per extra piece.
#[test]
fn text_widths_follow_the_drawn_layout_and_differ_from_the_mirrored_library_only_for_split_texts() {
    let Some(font) = roboto() else { return };
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/svg/test_files/text_widths");
    // (document, the mirrored library's left and right, the native left and right)
    let cases = [
        ("p1", 10.0, 57.0, 10.0, 57.0),   // one piece
        ("p2", 10.0, 57.0, 10.0, 57.0),   // two pieces whose roundings cancel
        ("p3", 10.0, 58.0, 10.0, 57.0),   // five pieces: one more unit of rounding
        ("p4", 10.0, 157.0, 10.0, 157.0), // three pieces, two sizes
        ("p5", 10.0, 137.0, 10.0, 137.0), // one piece with kerning pairs (AV VA AT TA Wa av)
        ("p6", 10.0, 143.0, 10.0, 137.0), // the same split at four kerning pairs: their kerning lost there + rounding
        ("p7", 176.5, 223.5, 176.5, 223.5), // two pieces, middle-anchored
        ("p8", 10.0, 31.0, 10.0, 31.0),   // italic
    ];
    for (name, ref_left, ref_right, left, right) in cases {
        let text = std::fs::read_to_string(dir.join(format!("{name}.svg"))).unwrap();
        let svg = DrawingSvg::from_svg(&text, &DrawingSvgOptions { fonts: vec![font.clone()], ..DrawingSvgOptions::default() }).unwrap();
        let tree = svg.element_tree();
        let b = tree.nodes()[tree.find("t").unwrap()].geometry_bounds.unwrap();
        assert!((b.x0 - left).abs() < 1e-6 && (b.x1 - right).abs() < 1e-6, "{name}: {b:?}");
        // The box is the drawn layout's (its advances) made a whole number of units wide.
        let drawn = svg.scene().text_boxes["t"];
        assert!(b.width() >= drawn.width() && b.width() - drawn.width() < 1.0, "{name}");
        // The documented difference from the mirrored library.
        assert!(ref_left <= b.x0 + 1e-6 && ref_right >= b.x1 - 1e-6, "{name}: never wider than the mirrored library's");
    }
}
