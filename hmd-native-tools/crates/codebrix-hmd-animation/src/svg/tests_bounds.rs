//! Host tests: what a document declares about its size, the bounds of what it draws, the natural
//! source of a size-less document (the .NET GameEngine's rule, on the four documents of its own
//! SvgResourceTests), a shape fitted by a source rectangle, and the clip to the document box.

use std::sync::Arc;

use kurbo::{Rect, Shape};

use crate::color::Color;
use crate::drawing_session::DrawingSession;
use crate::drawing_session_options::DrawingSessionOptions;
use crate::geometry::{PointF, RectangleF};
use crate::rendering::VectorScene;
use crate::svg::*;

fn load(markup: &str) -> Arc<DrawingSvg> {
    Arc::new(DrawingSvg::from_svg(markup, &DrawingSvgOptions::default()).expect("loads"))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn near_rect(a: RectangleF, b: RectangleF) -> bool {
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

fn near_point(a: PointF, b: (f32, f32)) -> bool {
    near(a.x, b.0) && near(a.y, b.1)
}

// The four documents of the .NET GameEngine's SvgResourceTests.
const ORIGIN_ANCHORED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="16" viewBox="0 0 24 16"><rect x="0" y="0" width="24" height="16" fill="#ff0000"/></svg>"##;
const NEGATIVE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg"><rect x="-24" y="-16" width="24" height="16" fill="#ff0000"/></svg>"##;
const STRADDLING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg"><rect x="-12" y="-8" width="24" height="16" fill="#ff0000"/></svg>"##;
const OFFSET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg"><rect x="40" y="40" width="24" height="16" fill="#ff0000"/></svg>"##;

const RECT: &str = r##"<rect x="-12" y="-8" width="24" height="16" fill="#00f"/>"##;

fn with_root(attributes: &str) -> Arc<DrawingSvg> {
    load(&format!(r##"<svg xmlns="http://www.w3.org/2000/svg" {attributes}>{RECT}</svg>"##))
}

#[test]
fn declares_size_follows_the_rule_usvg_sizes_a_document_by() {
    //Arrange
    let view_box = with_root(r#"viewBox="0 0 10 10""#);
    let both = with_root(r#"width="10" height="20px""#);
    let neither = with_root("");
    let width_only = with_root(r#"width="10""#);
    let percent = with_root(r#"width="100%" height="10""#);
    let empty_view_box = with_root(r#"viewBox="0 0 0 10""#);
    //Act
    let declared = [view_box.declares_size(), both.declares_size(), neither.declares_size(), width_only.declares_size(), percent.declares_size(), empty_view_box.declares_size()];
    //Assert
    assert_eq!(declared, [true, true, false, false, false, false]);
}

#[test]
fn natural_source_follows_the_dotnet_rule_for_the_four_documents() {
    //Arrange
    let anchored = load(ORIGIN_ANCHORED);
    let negative = load(NEGATIVE);
    let straddling = load(STRADDLING);
    let offset = load(OFFSET);
    //Act
    let sources = [anchored.natural_source(), negative.natural_source(), straddling.natural_source(), offset.natural_source()];
    //Assert
    assert_eq!(sources[0], None, "a document that declares its size shows its own box");
    assert!(near_rect(sources[1].expect("negative"), RectangleF::new(-24.0, -16.0, 24.0, 16.0)), "pulled whole into view: {:?}", sources[1]);
    assert!(near_rect(sources[2].expect("straddling"), RectangleF::new(-12.0, -8.0, 24.0, 16.0)), "kept whole: {:?}", sources[2]);
    assert!(near_rect(sources[3].expect("offset"), RectangleF::new(0.0, 0.0, 64.0, 56.0)), "still starts at the origin: {:?}", sources[3]);
    assert_eq!(anchored.natural_bounds(), anchored.bounds());
    assert!(near_rect(straddling.natural_bounds(), RectangleF::new(-12.0, -8.0, 24.0, 16.0)));
}

#[test]
fn a_size_less_document_drawn_around_the_origin_lies_partly_outside_its_box() {
    //Arrange
    let straddling = load(STRADDLING);
    let negative = load(NEGATIVE);
    //Act
    let (box_of_straddling, drawn) = (straddling.bounds(), straddling.drawn_bounds().expect("draws"));
    //Assert
    assert!(near_rect(box_of_straddling, RectangleF::new(0.0, 0.0, 12.0, 8.0)), "usvg's box runs from the origin to the drawing's corner: {box_of_straddling:?}");
    assert!(near_rect(drawn, RectangleF::new(-12.0, -8.0, 24.0, 16.0)));
    assert!(!negative.declares_size());
    assert!(negative.drawn_bounds().expect("draws").right() <= 0.0, "wholly outside its box");
}

#[test]
fn drawn_bounds_widen_strokes_by_their_outline_with_caps() {
    //Arrange
    let butt = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><line x1="10" y1="20" x2="30" y2="20" stroke="#000" stroke-width="4"/></svg>"##);
    let square = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><line x1="10" y1="20" x2="30" y2="20" stroke="#000" stroke-width="4" stroke-linecap="square"/></svg>"##);
    //Act
    let (b, s) = (butt.drawn_bounds().expect("draws"), square.drawn_bounds().expect("draws"));
    //Assert
    assert!(near_rect(b, RectangleF::new(10.0, 18.0, 20.0, 4.0)), "{b:?}");
    assert!(near_rect(s, RectangleF::new(8.0, 18.0, 24.0, 4.0)), "{s:?}");
}

#[test]
fn drawn_bounds_follow_a_rotation_exactly_and_are_none_for_nothing_drawn() {
    //Arrange
    let turned = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><circle cx="0" cy="0" r="10" fill="#0f0" transform="translate(50 50) rotate(30)"/></svg>"##);
    let nothing = load(r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="none"/></svg>"##);
    //Act
    let r = turned.drawn_bounds().expect("draws");
    //Assert
    // The circle is four cubic arcs, a little outside the true circle between their ends.
    let round = |v: f32| (v * 100.0).round() / 100.0;
    assert_eq!((round(r.x), round(r.y), round(r.width), round(r.height)), (40.0, 40.0, 20.0, 20.0), "a turned circle's box is the circle's, not its turned box: {r:?}");
    assert_eq!(nothing.drawn_bounds(), None);
    assert_eq!(nothing.natural_source(), None);
    assert_eq!(nothing.drawn_bounds(), None, "the second call reads the kept answer");
}

#[test]
fn drawn_bounds_keep_inside_clips_and_mask_regions_and_leave_out_mask_content() {
    //Arrange
    let clipped = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><clipPath id="c"><rect x="0" y="0" width="10" height="10"/></clipPath><rect x="-20" y="-20" width="60" height="60" clip-path="url(#c)"/></svg>"##);
    let masked = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><mask id="m" mask-type="alpha" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="100"><rect x="-50" y="-50" width="300" height="300" fill="#fff"/></mask><rect x="10" y="10" width="20" height="20" fill="#f00" mask="url(#m)"/></svg>"##);
    let narrow = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><mask id="m" mask-type="alpha" maskUnits="userSpaceOnUse" x="0" y="0" width="15" height="100"><rect x="-50" y="-50" width="300" height="300" fill="#fff"/></mask><rect x="10" y="10" width="20" height="20" fill="#f00" mask="url(#m)"/></svg>"##);
    //Act
    let (c, m, n) = (clipped.drawn_bounds().expect("draws"), masked.drawn_bounds().expect("draws"), narrow.drawn_bounds().expect("draws"));
    //Assert
    assert!(near_rect(c, RectangleF::new(0.0, 0.0, 10.0, 10.0)), "{c:?}");
    assert!(near_rect(m, RectangleF::new(10.0, 10.0, 20.0, 20.0)), "the mask's own content is not drawn: {m:?}");
    assert!(near_rect(n, RectangleF::new(10.0, 10.0, 5.0, 20.0)), "kept inside the mask's region: {n:?}");
}

#[test]
fn drawn_bounds_of_a_filtered_group_are_its_filter_region() {
    //Arrange: a blur whose reach (three standard deviations) lies inside its region, and a flood
    let blurred = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><filter id="b" x="-0.5" y="-0.5" width="2" height="2"><feGaussianBlur stdDeviation="2"/></filter><rect x="10" y="10" width="20" height="20" fill="#f00" filter="url(#b)"/></svg>"##);
    let flooded = load(r##"<svg xmlns="http://www.w3.org/2000/svg"><filter id="f" x="0" y="0" width="100" height="50" filterUnits="userSpaceOnUse"><feFlood flood-color="#0f0"/></filter><rect x="10" y="10" width="5" height="5" filter="url(#f)"/></svg>"##);
    //Act
    let (r, f) = (blurred.drawn_bounds().expect("draws"), flooded.drawn_bounds().expect("draws"));
    //Assert: what the filter can paint (its region), not only what the element itself draws
    assert!(near_rect(r, RectangleF::new(0.0, 0.0, 40.0, 40.0)), "the blur's region: {r:?}");
    assert!(near_rect(f, RectangleF::new(0.0, 0.0, 100.0, 50.0)), "the flood's region: {f:?}");
}

#[test]
fn a_shape_without_a_source_fits_the_document_box_as_before() {
    //Arrange
    let svg = load(ORIGIN_ANCHORED);
    let dest = RectangleF::new(10.0, 20.0, 96.0, 32.0);
    //Act
    let shape = DrawingSvgShape::new(svg, dest, DrawingSvgAspect::Meet);
    //Assert
    assert_eq!(shape.source, None);
    assert!(!shape.clip_to_document);
    assert_eq!(shape.content_transform(), DrawingSvgAspect::Meet.fit(24.0, 16.0, dest));
    assert_eq!(shape.content_bounds(), RectangleF::new(34.0, 20.0, 48.0, 32.0));
}

#[test]
fn a_source_rectangle_is_fitted_into_the_destination_in_every_fit_mode() {
    //Arrange
    let svg = load(NEGATIVE);
    let dest = RectangleF::new(0.0, 0.0, 48.0, 32.0);
    let wide = RectangleF::new(0.0, 0.0, 96.0, 32.0);
    let mut stretch = DrawingSvgShape::new(svg.clone(), dest, DrawingSvgAspect::Stretch);
    let mut meet = DrawingSvgShape::new(svg.clone(), wide, DrawingSvgAspect::Meet);
    let mut none = DrawingSvgShape::new(svg.clone(), RectangleF::new(5.0, 5.0, 10.0, 10.0), DrawingSvgAspect::None);
    //Act
    for shape in [&mut stretch, &mut meet, &mut none] {
        shape.source = svg.natural_source();
    }
    //Assert
    assert!(near_point(stretch.map_to_calibrated(PointF::new(-24.0, -16.0)), (0.0, 0.0)));
    assert!(near_point(stretch.map_to_calibrated(PointF::new(0.0, 0.0)), (48.0, 32.0)));
    assert!(near_rect(stretch.get_bounds(), dest));
    assert!(near_rect(meet.content_bounds(), RectangleF::new(24.0, 0.0, 48.0, 32.0)), "scale 2, centred: {:?}", meet.content_bounds());
    assert!(near_point(none.map_to_calibrated(PointF::new(-24.0, -16.0)), (5.0, 5.0)), "the source's corner at the destination's corner");
    let list = stretch.draw_list_at(0.0);
    let fill = list.commands.iter().find_map(|c| match c {
        SvgDrawCommand::Fill { path, transform, .. } => Some((*transform * (**path).clone()).bounding_box()),
        _ => None,
    });
    let fill = fill.expect("the rect is filled");
    assert!((fill.x0 - 0.0).abs() < 1e-6 && (fill.y0 - 0.0).abs() < 1e-6 && (fill.x1 - 48.0).abs() < 1e-6 && (fill.y1 - 32.0).abs() < 1e-6, "the whole drawing fills the destination: {fill:?}");
}

#[test]
fn a_source_without_a_positive_size_counts_as_none() {
    //Arrange
    let svg = load(ORIGIN_ANCHORED);
    let dest = RectangleF::new(0.0, 0.0, 48.0, 32.0);
    let plain = DrawingSvgShape::new(svg.clone(), dest, DrawingSvgAspect::Meet);
    let mut flat = plain.clone();
    let mut bad = plain.clone();
    //Act
    flat.source = Some(RectangleF::new(1.0, 1.0, 0.0, 5.0));
    bad.source = Some(RectangleF::new(f32::NAN, 0.0, 5.0, 5.0));
    //Assert
    assert_eq!(flat.content_transform(), plain.content_transform());
    assert_eq!(bad.content_bounds(), plain.content_bounds());
    assert!(flat != plain, "the setting itself still counts for equality");
}

fn first_clip(list: &SvgDrawList) -> Option<Rect> {
    match list.commands.first() {
        Some(SvgDrawCommand::PushClip { shapes }) => Some(shapes[0].path.bounding_box()),
        _ => None,
    }
}

fn clip_count(list: &SvgDrawList) -> usize {
    list.commands.iter().filter(|c| matches!(c, SvgDrawCommand::PushClip { .. })).count()
}

#[test]
fn clip_to_document_clips_meet_stretch_and_none_to_the_fitted_box() {
    //Arrange
    let bleeding = load(r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect x="-10" y="0" width="40" height="10" fill="#f00"/></svg>"##);
    let wide = RectangleF::new(0.0, 0.0, 80.0, 20.0);
    let mut lists = Vec::new();
    //Act
    for aspect in [DrawingSvgAspect::Meet, DrawingSvgAspect::Stretch, DrawingSvgAspect::None] {
        let mut shape = DrawingSvgShape::new(bleeding.clone(), wide, aspect);
        let off = shape.draw_list_at(0.0);
        shape.clip_to_document = true;
        lists.push((off, shape.draw_list_at(0.0), shape.content_bounds()));
    }
    //Assert
    for (off, on, fitted) in &lists {
        assert_eq!(clip_count(off), 0, "off by default: nothing changes");
        let clip = first_clip(on).expect("the list starts with the document's clip");
        assert!((clip.x0 as f32 - fitted.x).abs() < 1e-4 && (clip.y0 as f32 - fitted.y).abs() < 1e-4 && (clip.x1 as f32 - fitted.right()).abs() < 1e-4 && (clip.y1 as f32 - fitted.bottom()).abs() < 1e-4, "{clip:?} is {fitted:?}");
        assert!(matches!(on.commands.last(), Some(SvgDrawCommand::Pop)));
        assert_eq!(on.commands.len(), off.commands.len() + 2);
    }
    assert!(near_rect(lists[0].2, RectangleF::new(20.0, 0.0, 40.0, 20.0)), "Meet: the 20 x 10 box at scale 2, centred");
}

#[test]
fn clip_to_document_adds_nothing_to_slice_which_clips_to_the_destination() {
    //Arrange
    let svg = load(ORIGIN_ANCHORED);
    let dest = RectangleF::new(0.0, 0.0, 48.0, 48.0);
    let mut shape = DrawingSvgShape::new(svg, dest, DrawingSvgAspect::Slice);
    let before = shape.draw_list_at(0.0);
    //Act
    shape.clip_to_document = true;
    let after = shape.draw_list_at(0.0);
    //Assert
    assert_eq!(clip_count(&after), 1);
    assert_eq!(after, before);
    assert_eq!(first_clip(&after), Some(Rect::new(0.0, 0.0, 48.0, 48.0)));
}

#[test]
fn a_session_draws_a_shape_with_a_source_and_its_clip() {
    //Arrange
    let mut s = DrawingSession::new(DrawingSessionOptions { calibration_size: (96, 32), layer_opacity: 255, ..DrawingSessionOptions::default() });
    s.add_layer("Svg", Color::WHITE);
    let svg = load(STRADDLING);
    let mut shape = DrawingSvgShape::new(svg.clone(), RectangleF::new(0.0, 0.0, 96.0, 32.0), DrawingSvgAspect::Meet);
    shape.source = svg.natural_source();
    shape.clip_to_document = true;
    //Act
    let id = s.draw_svg_shape(shape);
    let mut scene = VectorScene::new();
    s.render(&mut scene, 96, 32);
    //Assert
    assert_eq!(scene.item_kinds(), "LCFPP", "the layer, the document's clip, the fill");
    let bounds = s.find_element(id).unwrap().get_bounds().expect("bounds");
    assert!(near_rect(bounds, RectangleF::new(24.0, 0.0, 48.0, 32.0)), "the natural source fitted: {bounds:?}");
    let centre = s.get_svg(id).unwrap().map_to_calibrated(PointF::new(0.0, 0.0));
    assert!(near_point(centre, (48.0, 16.0)), "a symbol drawn around the origin lands in the middle: {centre:?}");
}
