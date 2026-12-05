//! GPU PROOF OF THE LOTTIE FEATURES velato reads past and the crate draws itself: stroke dashes,
//! the even-odd fill rule, a gradient's own opacity and its opacity stops, and an animated split
//! position on a shape group's transform. Each of the crate's four small test documents
//! (`src/lottie/test_files/feature_*.json`, 200 x 200, 10 frames a second) is drawn as a Lottie
//! element of a 400 x 400 drawing (scale 2) at 1 second (frame 10) and checked at points computed
//! by hand from its JSON; the pictures are written as `lottie-feature-<name>.png`. Skipped (with
//! SKIPPED printed) on a machine without a Vulkan adapter.

mod support;

use std::sync::Arc;

use codebrix_hmd_animation::lottie::{DrawingLottie, DrawingLottieAspect, DrawingLottieOptions, LottiePlayOptions};
use codebrix_hmd_animation::vr::description::*;
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_animation::{Color, RectangleF};

const W: u32 = 400;
const H: u32 = 400;
const BACKGROUND: [u8; 3] = [245, 245, 240];

/// The document drawn at `time` seconds, filling the drawing; straight RGBA rows.
fn render(p: &support::Proof, name: &str, json: &str, time: f64) -> Vec<u8> {
    let lottie = Arc::new(DrawingLottie::from_json(json, &DrawingLottieOptions::default()).expect("the document loads"));
    assert!(lottie.report().is_empty(), "{name}: {:?}", lottie.report());
    let mut layer = LayerDescription::new("lottie", Color::from_rgb(0, 0, 0));
    layer.elements.push(ElementDescription::new(ElementKind::Lottie { document: 0, destination: RectangleF::new(0.0, 0.0, W as f32, H as f32), aspect: DrawingLottieAspect::Meet, options: LottiePlayOptions::default(), images: Vec::new() }));
    let description = DrawingDescription { calibration_size: (W, H), background: Color::from_rgb(BACKGROUND[0], BACKGROUND[1], BACKGROUND[2]), layers: vec![layer], ..DrawingDescription::default() };
    let resources = DrawingResources { lotties: vec![lottie], ..DrawingResources::default() };
    let mut drawing = Drawing::new(&description, &resources, &FontSet::new()).expect("the drawing builds");
    drawing.set_time(time);
    let rgba = drawing.export_pixels(&p.gpu, W, H).expect("the drawing exports");
    support::write_png(&format!("lottie-feature-{name}.png"), W, H, &rgba);
    rgba
}

/// The pixel at document point (x, y) (scale 2).
fn at(rgba: &[u8], x: f64, y: f64) -> [u8; 3] {
    let (px, py) = ((x * 2.0) as usize, (y * 2.0) as usize);
    let o = (py * W as usize + px) * 4;
    [rgba[o], rgba[o + 1], rgba[o + 2]]
}

fn close(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b.iter()).all(|(p, q)| p.abs_diff(*q) <= tolerance)
}

fn is_background(rgba: &[u8], x: f64, y: f64) -> bool {
    close(at(rgba, x, y), BACKGROUND, 3)
}

#[test]
fn stroke_dashes_leave_gaps_where_the_pattern_says() {
    let Some(p) = support::proof() else { return };
    let rgba = render(&p, "dashes", include_str!("../src/lottie/test_files/feature_dashes.json"), 1.0);
    // The static line (y 30): dashes 20, gaps 20 from x 20.
    for x in [30.0, 70.0, 110.0, 150.0] {
        assert!(close(at(&rgba, x, 30.0), [217, 51, 51], 6), "a dash at ({x}, 30): {:?}", at(&rgba, x, 30.0));
    }
    for x in [50.0, 90.0, 130.0, 170.0] {
        assert!(is_background(&rgba, x, 30.0), "a gap at ({x}, 30): {:?}", at(&rgba, x, 30.0));
    }
    // The moving line (y 60) at offset 10: dash 20..30, gap 30..50, dash 50..70, gap 70..90.
    assert!(is_background(&rgba, 40.0, 60.0), "{:?}", at(&rgba, 40.0, 60.0));
    assert!(close(at(&rgba, 60.0, 60.0), [38, 89, 217], 6), "{:?}", at(&rgba, 60.0, 60.0));
    assert!(is_background(&rgba, 80.0, 60.0), "{:?}", at(&rgba, 80.0, 60.0));
}

#[test]
fn even_odd_fills_leave_their_holes_and_non_zero_fills_do_not() {
    let Some(p) = support::proof() else { return };
    let rgba = render(&p, "even-odd", include_str!("../src/lottie/test_files/feature_even_odd.json"), 1.0);
    let purple = [128, 51, 179];
    assert!(is_background(&rgba, 55.0, 55.0), "the even-odd star's centre is a hole: {:?}", at(&rgba, 55.0, 55.0));
    assert!(close(at(&rgba, 145.0, 55.0), purple, 4), "the non-zero star's centre is filled: {:?}", at(&rgba, 145.0, 55.0));
    assert!(close(at(&rgba, 55.0, 20.0), purple, 4), "the even-odd star's points are filled: {:?}", at(&rgba, 55.0, 20.0));
    assert!(is_background(&rgba, 55.0, 145.0), "the square frame's middle is a hole: {:?}", at(&rgba, 55.0, 145.0));
    assert!(close(at(&rgba, 85.0, 145.0), [242, 140, 26], 4), "the square frame: {:?}", at(&rgba, 85.0, 145.0));
    assert!(is_background(&rgba, 145.0, 145.0), "the gradient ring's middle is a hole: {:?}", at(&rgba, 145.0, 145.0));
    assert!(!is_background(&rgba, 175.0, 145.0), "the gradient ring: {:?}", at(&rgba, 175.0, 145.0));
}

#[test]
fn a_gradients_opacity_and_opacity_stops_show_the_background_through_it() {
    let Some(p) = support::proof() else { return };
    let rgba = render(&p, "gradient-opacity", include_str!("../src/lottie/test_files/feature_gradient_opacity.json"), 1.0);
    // The linear gradient at 50%: its red end mixes with the background.
    let red_end = at(&rgba, 12.0, 50.0);
    assert!(red_end[0] > 220 && red_end[1] > 60 && red_end[1] < 200, "red at half opacity over the light background: {red_end:?}");
    // The opacity stops 1, 0, 1: (nearly) opaque ends, the background in the middle.
    let (left, right) = (at(&rgba, 106.0, 150.0), at(&rgba, 184.0, 150.0));
    assert!(left[0] > 220 && left[1] < 80 && left[2] < 80, "red at the left end: {left:?}");
    assert!(is_background(&rgba, 145.0, 150.0), "{:?}", at(&rgba, 145.0, 150.0));
    assert!(right[2] > 220 && right[0] < 80 && right[1] < 100, "blue at the right end: {right:?}");
}

#[test]
fn an_animated_split_position_moves_the_group_by_its_own_x_and_y() {
    let Some(p) = support::proof() else { return };
    let rgba = render(&p, "split-position", include_str!("../src/lottie/test_files/feature_split_position.json"), 1.0);
    assert!(close(at(&rgba, 100.0, 130.0), [230, 51, 51], 4), "the mover at (100, 130): {:?}", at(&rgba, 100.0, 130.0));
    assert!(is_background(&rgba, 30.0, 40.0), "not left at its first position: {:?}", at(&rgba, 30.0, 40.0));
    assert!(close(at(&rgba, 40.0, 170.0), [51, 77, 230], 4), "the static split square: {:?}", at(&rgba, 40.0, 170.0));
    assert!(close(at(&rgba, 160.0, 100.0), [26, 153, 77], 4), "the layer's split position: {:?}", at(&rgba, 160.0, 100.0));
}
