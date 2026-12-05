//! Host tests: the features velato reads past and the crate draws itself - stroke dashes, the
//! even-odd fill rule, a gradient's own opacity and its opacity stops, animated split positions
//! on a shape group's transform - checked in the draw list at known frames against values
//! computed by hand from the JSON.

use kurbo::{Affine, Point, Rect};

use crate::color::Color;
use crate::lottie::test_support::*;
use crate::lottie::*;

const DASHES: &str = include_str!("test_files/feature_dashes.json");
const EVEN_ODD: &str = include_str!("test_files/feature_even_odd.json");
const GRADIENT: &str = include_str!("test_files/feature_gradient_opacity.json");
const SPLIT: &str = include_str!("test_files/feature_split_position.json");

/// The document's draws at `frame` in JSON order (velato draws a layer's items last first).
fn json_order(json: &str, frame: f64) -> Vec<LottieDrawCommand> {
    let list = load(json).draw_list(frame, Affine::IDENTITY, 1.0, true);
    let mut d: Vec<LottieDrawCommand> = draws(&list).into_iter().cloned().collect();
    d.reverse();
    d
}

fn stroke_of(c: &LottieDrawCommand) -> &LottieStroke {
    let LottieDrawCommand::Stroke { stroke, .. } = c else { panic!("a stroke: {c:?}") };
    stroke
}

fn stops_of(paint: &LottiePaint) -> &[LottieGradientStop] {
    match paint {
        LottiePaint::Linear(g) => &g.stops,
        LottiePaint::Radial(g) => &g.stops,
        LottiePaint::Solid(_) => panic!("a gradient"),
    }
}

fn centre(r: Rect) -> Point {
    r.center()
}

#[test]
fn dashes_are_drawn_with_their_pattern_offset_and_the_strokes_width_at_the_frame() {
    //Arrange
    let lottie = load(DASHES);
    //Act
    let d = json_order(DASHES, 10.0);
    //Assert
    assert!(lottie.report().is_empty(), "{:?}", lottie.report());
    assert_eq!(d.len(), 4);
    let s = stroke_of(&d[0]);
    assert_eq!((s.dash_array.clone(), s.dash_offset, s.width, s.cap), (Some(vec![20.0, 20.0]), 0.0, 10.0, LottieLineCap::Butt));
    let s = stroke_of(&d[1]);
    assert_eq!(s.dash_array, Some(vec![20.0, 20.0]));
    assert!(near(s.dash_offset, 10.0, 1e-6), "the offset animates 0 -> 20 over frames 0..20: {}", s.dash_offset);
    let s = stroke_of(&d[2]);
    assert_eq!((s.dash_array.clone(), s.cap, s.join), (Some(vec![15.0, 15.0]), LottieLineCap::Round, LottieLineJoin::Round), "an odd pattern is repeated once");
    assert!(near(s.width, 8.0, 1e-6), "the width animates 4 -> 12: {}", s.width);
    assert_eq!(s.paint, LottiePaint::Solid(Color::from_rgb(26, 153, 77)));
    let s = stroke_of(&d[3]);
    assert_eq!((s.dash_array.clone(), s.width, s.cap, s.join), (Some(vec![10.0, 10.0, 2.0, 10.0]), 6.0, LottieLineCap::Square, LottieLineJoin::Miter));
    assert!(matches!(s.paint, LottiePaint::Linear(_)), "a dashed gradient stroke keeps its gradient");
    let k = s.to_kurbo();
    assert_eq!((k.dash_pattern.as_slice(), k.dash_offset), ([10.0, 10.0, 2.0, 10.0].as_slice(), 0.0));
}

#[test]
fn a_dashed_stroke_in_a_precomposition_uses_the_precompositions_own_time() {
    //Arrange: the moving-offset line (offset = its frame) inside a precomposition that starts at
    // frame 4 and plays at half speed (stretch 2)
    let doc = r#"{
        "v": "5.7.0", "fr": 10, "ip": 0, "op": 40, "w": 200, "h": 100,
        "assets": [{ "id": "inner", "layers": [{
            "ty": 4, "ind": 1, "nm": "line", "ip": 0, "op": 40, "st": 0, "sr": 1,
            "ks": { "o": { "a": 0, "k": 100 }, "r": { "a": 0, "k": 0 }, "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] } },
            "shapes": [
                { "ty": "sh", "ks": { "a": 0, "k": { "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]], "v": [[10, 50], [190, 50]], "c": false } } },
                { "ty": "st", "c": { "a": 0, "k": [0, 0, 0, 1] }, "o": { "a": 0, "k": 100 }, "w": { "a": 0, "k": 4 }, "lc": 1, "lj": 1,
                  "d": [{ "n": "d", "v": { "a": 0, "k": 8 } }, { "n": "g", "v": { "a": 0, "k": 8 } },
                        { "n": "o", "v": { "a": 1, "k": [{ "t": 0, "s": [0], "o": { "x": [0], "y": [0] }, "i": { "x": [1], "y": [1] } }, { "t": 40, "s": [40] }] } }] }
            ]
        }]}],
        "layers": [{ "ty": 0, "ind": 1, "nm": "instance", "refId": "inner", "ip": 0, "op": 40, "st": 4, "sr": 2, "w": 200, "h": 100,
                     "ks": { "o": { "a": 0, "k": 100 }, "r": { "a": 0, "k": 0 }, "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] } } }]
    }"#;
    for (frame, local) in [(10.0, 3.0), (24.0, 10.0)] {
        //Act
        let d = json_order(doc, frame);
        //Assert
        assert!(near(stroke_of(&d[0]).dash_offset, local, 1e-6), "frame {frame} is the precomposition's frame {local}: {}", stroke_of(&d[0]).dash_offset);
    }
}

#[test]
fn even_odd_fills_keep_their_rule_and_non_zero_fills_theirs() {
    //Arrange
    let lottie = load(EVEN_ODD);
    //Act
    let d = json_order(EVEN_ODD, 10.0);
    //Assert
    assert!(lottie.report().is_empty(), "{:?}", lottie.report());
    let rules: Vec<LottieFillRule> = d.iter().map(|c| if let LottieDrawCommand::Fill { rule, .. } = c { *rule } else { panic!("fills only: {c:?}") }).collect();
    assert_eq!(rules, vec![LottieFillRule::EvenOdd, LottieFillRule::NonZero, LottieFillRule::EvenOdd, LottieFillRule::EvenOdd]);
    let LottieDrawCommand::Fill { paint, opacity, .. } = &d[0] else { unreachable!() };
    assert_eq!((paint, *opacity), (&LottiePaint::Solid(Color::from_rgb(128, 51, 179)), 1.0), "the fill's colour and opacity are velato's");
    let LottieDrawCommand::Fill { paint, path, .. } = &d[3] else { unreachable!() };
    assert!(matches!(paint, LottiePaint::Linear(_)));
    assert_eq!(path.elements().iter().filter(|e| matches!(e, kurbo::PathEl::MoveTo(_))).count(), 2, "the ring's two ellipses are one path");
    assert_eq!(LottieFillRule::EvenOdd.to_peniko(), peniko::Fill::EvenOdd);
}

#[test]
fn a_gradients_own_opacity_is_applied_static_and_animated() {
    //Arrange
    let lottie = load(GRADIENT);
    //Act
    let d = json_order(GRADIENT, 10.0);
    //Assert
    assert!(lottie.report().is_empty(), "{:?}", lottie.report());
    let LottieDrawCommand::Fill { paint, opacity, .. } = &d[0] else { panic!("{:?}", d[0]) };
    assert_eq!(*opacity, 1.0, "a gradient's opacity is in its stops");
    assert_eq!(stops_of(paint).iter().map(|s| s.color.a).collect::<Vec<_>>(), vec![128, 128], "o 50");
    let LottieDrawCommand::Fill { paint, .. } = &d[1] else { panic!("{:?}", d[1]) };
    assert!(matches!(paint, LottiePaint::Radial(_)));
    assert_eq!(stops_of(paint).iter().map(|s| s.color.a).collect::<Vec<_>>(), vec![153, 153], "o animates 100 -> 20: 60 at frame 10");
    let s = stroke_of(&d[2]);
    assert_eq!(stops_of(&s.paint).iter().map(|s| s.color.a).collect::<Vec<_>>(), vec![102, 102], "a gradient stroke's o 40");
    let at_0 = json_order(GRADIENT, 0.0);
    let LottieDrawCommand::Fill { paint, .. } = &at_0[1] else { unreachable!() };
    assert_eq!(stops_of(paint)[0].color.a, 255, "o 100 at frame 0");
}

#[test]
fn opacity_stops_are_drawn_where_they_are_not_only_at_the_colour_stops() {
    //Arrange: red (0) to blue (1); opacity 1 at 0, 0 at 0.5, 1 at 1 - velato alone gives both colour
    // stops the smallest opacity (0) and draws nothing
    let d = json_order(GRADIENT, 10.0);
    //Act
    let LottieDrawCommand::Fill { paint, .. } = &d[3] else { panic!("{:?}", d[3]) };
    let stops = stops_of(paint);
    //Assert
    assert_eq!(stops, &[
        LottieGradientStop { offset: 0.0, color: Color::from_rgba(230, 26, 26, 255) },
        LottieGradientStop { offset: 0.5, color: Color::from_rgba(128, 38, 128, 0) },
        LottieGradientStop { offset: 1.0, color: Color::from_rgba(26, 51, 230, 255) },
    ]);
}

#[test]
fn animated_colours_with_opacity_stops_are_evaluated_at_the_frame_and_faded_by_the_layers_above() {
    //Arrange: two keyframes of colours and opacities, a layer at 50% opacity
    let doc = r#"{
        "v": "5.7.0", "fr": 10, "ip": 0, "op": 20, "w": 100, "h": 100,
        "layers": [{ "ty": 4, "ind": 1, "nm": "g", "ip": 0, "op": 20, "st": 0, "sr": 1,
            "ks": { "o": { "a": 0, "k": 50 }, "r": { "a": 0, "k": 0 }, "p": { "a": 0, "k": [0, 0] }, "a": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [100, 100] } },
            "shapes": [
                { "ty": "rc", "p": { "a": 0, "k": [50, 50] }, "s": { "a": 0, "k": [80, 80] }, "r": { "a": 0, "k": 0 } },
                { "ty": "gf", "t": 1, "r": 1, "o": { "a": 0, "k": 100 }, "s": { "a": 0, "k": [10, 50] }, "e": { "a": 0, "k": [90, 50] },
                  "g": { "p": 2, "k": { "a": 1, "k": [
                      { "t": 0, "s": [0, 1, 0, 0, 1, 0, 0, 1, 0.25, 1, 0.75, 0], "o": { "x": [0], "y": [0] }, "i": { "x": [1], "y": [1] } },
                      { "t": 20, "s": [0, 0, 1, 0, 1, 0, 0, 1, 0.25, 0, 0.75, 1] } ] } } }
            ] }]
    }"#;
    //Act
    let d = json_order(doc, 10.0);
    let LottieDrawCommand::Fill { paint, .. } = &d[0] else { panic!("{:?}", d[0]) };
    //Assert: at frame 10 the first colour is (0.5, 0.5, 0) and both opacity stops are 0.5, times
    // the layer's 0.5
    let stops = stops_of(paint);
    let offsets: Vec<f32> = stops.iter().map(|s| s.offset).collect();
    assert_eq!(offsets, vec![0.0, 0.25, 0.75, 1.0]);
    assert_eq!(stops[0].color, Color::from_rgba(128, 128, 0, 64));
    assert_eq!(stops[3].color, Color::from_rgba(0, 0, 255, 64));
}

#[test]
fn an_animated_split_position_on_a_shape_group_moves_by_its_own_x_and_y_keyframes() {
    //Arrange
    let lottie = load(SPLIT);
    //Act
    let at_10 = json_order(SPLIT, 10.0);
    let at_3 = json_order(SPLIT, 3.0);
    //Assert
    assert!(lottie.report().is_empty(), "{:?}", lottie.report());
    // x: 30 -> 170 over 0..20, linear; y: held at 40 until 5, then 100 -> 160 over 5..15 (eased symmetrically)
    assert!(at(centre(device_bounds(&at_10[0])), 100.0, 130.0), "{:?}", device_bounds(&at_10[0]));
    assert!(at(centre(device_bounds(&at_3[0])), 51.0, 40.0), "{:?}", device_bounds(&at_3[0]));
    assert!(at(centre(device_bounds(&at_10[1])), 40.0, 170.0), "a static split position is exact");
    assert!(at(centre(device_bounds(&at_10[2])), 160.0, 100.0), "a layer's split position (velato's own)");
}

#[test]
fn documents_with_the_four_features_report_nothing_for_them() {
    //Arrange
    let not_drawn = load(include_str!("test_files/not_drawn.json"));
    //Act + Assert
    use DrawingLottieWarningKind as K;
    for kind in [K::StrokeDashesIgnored, K::EvenOddFillApproximated, K::GradientOpacityIgnored, K::SplitPositionApproximated] {
        assert!(!has(&not_drawn, kind), "{kind:?} is drawn now: {:#?}", not_drawn.report());
    }
}
