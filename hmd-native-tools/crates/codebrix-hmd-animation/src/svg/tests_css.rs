//! Host tests: the CSS @keyframes subset against hand-computed values (test_files/css_keyframes.svg).

use kurbo::Point;

use crate::svg::*;

fn load() -> DrawingSvg {
    DrawingSvg::from_svg(include_str!("test_files/css_keyframes.svg"), &DrawingSvgOptions::default()).expect("loads")
}

fn at(svg: &DrawingSvg, id: &str, t: f64) -> SvgPartOverride {
    svg.evaluate_animations(t).get(id).cloned().unwrap_or_default()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn maps(m: kurbo::Affine, p: (f64, f64), q: (f64, f64)) -> bool {
    let r = m * Point::new(p.0, p.1);
    (r.x - q.0).abs() < 1e-6 && (r.y - q.1).abs() < 1e-6
}

#[test]
fn class_selected_spin_turns_about_its_fill_box_centre() {
    //Arrange
    let svg = load();
    let id = svg.get_part_ids().into_iter().find(|i| i.starts_with(SYNTHETIC_ID_PREFIX)).expect("the .spin rect was named");
    //Act
    let m = at(&svg, &id, 0.5).transform.unwrap();
    let later = at(&svg, &id, 4.5).transform.unwrap();
    //Assert: 90 degrees about (20,20) maps (10,10) to (30,10); infinite.
    assert!(maps(m, (10.0, 10.0), (30.0, 10.0)));
    assert!(maps(later, (10.0, 10.0), (30.0, 10.0)));
}

#[test]
fn steps_alternate_and_fill_forwards() {
    //Arrange
    let svg = load();
    //Act / Assert: steps(4, end) - 0.3 -> 0.25; alternate second run 0.7 -> 0.5; ends at 0%.
    assert!(near(at(&svg, "pulse", 0.3).opacity.unwrap(), 0.25));
    assert!(near(at(&svg, "pulse", 1.3).opacity.unwrap(), 0.5));
    assert!(near(at(&svg, "pulse", 5.0).opacity.unwrap(), 0.0));
}

#[test]
fn child_combinator_cubic_bezier_delay_and_fill_both() {
    //Arrange
    let svg = load();
    let id = svg.get_part_ids().into_iter().filter(|i| i.starts_with(SYNTHETIC_ID_PREFIX)).nth(1).expect("the .draw path was named");
    //Act / Assert
    assert!(near(at(&svg, &id, 0.0).stroke_dash_offset.unwrap(), 100.0), "backwards fill during the delay");
    assert!(near(at(&svg, &id, 3.0).stroke_dash_offset.unwrap(), 50.0), "ease-in-out is 0.5 at the half");
    assert_eq!(at(&svg, &id, 3.0).stroke, Some(Some(crate::Color::from_rgb(128, 0, 0))), "from the static #000 to #ff0000");
    assert!(near(at(&svg, &id, 10.0).stroke_dash_offset.unwrap(), 0.0));
}

#[test]
fn missing_end_keyframes_use_the_static_value() {
    //Arrange
    let svg = load();
    //Act / Assert: only a 50% keyframe: none -> translate(10,20) -> none, linear over 2 s.
    assert!(maps(at(&svg, "slide", 0.5).transform.unwrap(), (0.0, 0.0), (5.0, 10.0)));
    assert!(maps(at(&svg, "slide", 1.0).transform.unwrap(), (0.0, 0.0), (10.0, 20.0)));
    assert!(maps(at(&svg, "slide", 1.5).transform.unwrap(), (0.0, 0.0), (5.0, 10.0)));
    assert_eq!(at(&svg, "slide", 3.0).transform, None);
}

#[test]
fn unsupported_css_is_reported() {
    //Arrange
    let svg = load();
    //Act
    let report = svg.report().join("\n");
    //Assert
    assert!(report.contains("@media"), "{report}");
    assert!(report.contains("[data-x]"), "{report}");
    assert_eq!(svg.animations().css_count(), 4);
}

#[test]
fn decomposition_round_trips_and_mismatched_lists_interpolate_through_it() {
    use crate::svg::animation::css_animation::{decompose, lerp_transform, parse_transform, recompose};
    //Arrange
    let m = kurbo::Affine::translate((7.0, -3.0)) * kurbo::Affine::rotate(0.6) * kurbo::Affine::skew(0.3, 0.0) * kurbo::Affine::scale_non_uniform(2.0, 0.5);
    //Act
    let back = recompose(&decompose(m));
    let a = parse_transform("translate(10px, 0) rotate(0deg)", (0.0, 0.0)).unwrap();
    let b = parse_transform("rotate(90deg) translate(10px, 0)", (0.0, 0.0)).unwrap();
    let half = lerp_transform(&a, &b, 0.5);
    //Assert
    for (x, y) in m.as_coeffs().iter().zip(back.as_coeffs()) {
        assert!((x - y).abs() < 1e-9, "{m:?} vs {back:?}");
    }
    // a = translate(10,0); b = rotate(90) then translate = the point (10,0) turned to (0,10), facing 90.
    // Halfway through the decomposition: translate (5,5), rotate 45 degrees (from 360 to 90 -> 360-..:
    // 0 is taken as 360 and the short way round is 360 -> 450 = 90; the half is 405 = 45).
    assert!(maps(half, (0.0, 0.0), (5.0, 5.0)));
    let dir = half * Point::new(1.0, 0.0) - half * Point::new(0.0, 0.0);
    assert!((dir.y.atan2(dir.x).to_degrees() - 45.0).abs() < 1e-6, "{dir:?}");
}

#[test]
fn missing_transform_keyframes_start_from_the_transform_attribute() {
    //Arrange
    let svg = DrawingSvg::from_svg(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><style>#r { animation: up 2s linear; } @keyframes up { to { transform: translate(10px, 20px); } }</style><rect id="r" width="5" height="5" transform="translate(30 0)"/></svg>"##, &DrawingSvgOptions::default()).unwrap();
    //Act / Assert: from the attribute translate(30,0) to translate(10,20); the half is (20,10).
    assert!(maps(at(&svg, "r", 0.0).transform.unwrap(), (0.0, 0.0), (30.0, 0.0)));
    assert!(maps(at(&svg, "r", 1.0).transform.unwrap(), (0.0, 0.0), (20.0, 10.0)));
}

/// Keyframes rules missing their 0% or 100% keyframe, linear over 4 s on elements without a
/// transform attribute (the transform origin is the view box's 0 0).
fn missing_endpoints() -> DrawingSvg {
    DrawingSvg::from_svg(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><style>
        #spin { animation: spin 4s linear; } @keyframes spin { to { transform: rotate(360deg); } }
        #unspin { animation: unspin 4s linear; } @keyframes unspin { from { transform: rotate(360deg); } }
        #half { animation: half 4s linear; } @keyframes half { to { transform: rotate(180deg); } }
        #late { animation: late 4s linear; } @keyframes late { 50% { transform: rotate(180deg); } to { transform: rotate(360deg); } }
        #move { animation: move 4s linear; } @keyframes move { to { transform: translate(10px, 20px); } }
        #grow { animation: grow 4s linear; } @keyframes grow { to { transform: scale(3); } }
        #fade { animation: fade 4s linear; } @keyframes fade { to { opacity: 0; } }
        #paint { animation: paint 4s linear; } @keyframes paint { to { fill: #ff0000; } }
        #unpaint { animation: unpaint 4s linear; } @keyframes unpaint { from { fill: #ff0000; } }
        </style>
        <rect id="spin" width="5" height="5"/><rect id="unspin" width="5" height="5"/><rect id="half" width="5" height="5"/>
        <rect id="late" width="5" height="5"/><rect id="move" width="5" height="5"/><rect id="grow" width="5" height="5"/>
        <rect id="fade" width="5" height="5" opacity="0.8"/><rect id="paint" width="5" height="5" fill="#0000ff"/>
        <rect id="unpaint" width="5" height="5" fill="#0000ff"/></svg>"##,
        &DrawingSvgOptions::default(),
    )
    .unwrap()
}

/// The angle (degrees, -180..180) the part's transform turns the x axis to at `t`.
fn turned(svg: &DrawingSvg, id: &str, t: f64) -> f64 {
    let m = at(svg, id, t).transform.unwrap_or_else(|| panic!("{id} has no transform at {t}"));
    let d = m * Point::new(1.0, 0.0) - m * Point::new(0.0, 0.0);
    d.y.atan2(d.x).to_degrees()
}

fn same_angle(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d < 1e-6 || 360.0 - d < 1e-6
}

#[test]
fn to_only_full_turn_starts_from_none_and_turns() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let angles: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|t| turned(&svg, "spin", *t)).collect();
    //Assert: none -> rotate(360deg) is rotate(0deg) -> rotate(360deg): 90, 180, 270 degrees.
    assert!(same_angle(angles[0], 90.0) && same_angle(angles[1], 180.0) && same_angle(angles[2], 270.0), "{angles:?}");
}

#[test]
fn from_only_full_turn_ends_at_none_and_turns() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let angles: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|t| turned(&svg, "unspin", *t)).collect();
    //Assert: rotate(360deg) -> none: 270, 180, 90 degrees.
    assert!(same_angle(angles[0], 270.0) && same_angle(angles[1], 180.0) && same_angle(angles[2], 90.0), "{angles:?}");
}

#[test]
fn to_only_half_turn_goes_the_positive_way() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let angles: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|t| turned(&svg, "half", *t)).collect();
    //Assert: none -> rotate(180deg): 45, 90, 135 degrees (not -45, -90, -135).
    assert!(same_angle(angles[0], 45.0) && same_angle(angles[1], 90.0) && same_angle(angles[2], 135.0), "{angles:?}");
}

#[test]
fn keyframes_starting_at_half_start_from_none() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let angles: Vec<f64> = [1.0, 2.0, 3.0].iter().map(|t| turned(&svg, "late", *t)).collect();
    //Assert: none -> rotate(180deg) over the first half, then on to rotate(360deg): 90, 180, 270.
    assert!(same_angle(angles[0], 90.0) && same_angle(angles[1], 180.0) && same_angle(angles[2], 270.0), "{angles:?}");
}

#[test]
fn to_only_translate_and_scale_start_from_none() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let moved = at(&svg, "move", 2.0).transform.unwrap();
    let grown = at(&svg, "grow", 2.0).transform.unwrap();
    //Assert: halfway to translate(10px, 20px) and to scale(3).
    assert!(maps(moved, (0.0, 0.0), (5.0, 10.0)), "{moved:?}");
    assert!(maps(grown, (1.0, 1.0), (2.0, 2.0)), "{grown:?}");
}

#[test]
fn to_only_and_from_only_opacity_and_fill_use_the_static_value() {
    //Arrange
    let svg = missing_endpoints();
    //Act
    let fade = at(&svg, "fade", 2.0).opacity.unwrap();
    let paint = at(&svg, "paint", 1.0).fill;
    let unpaint = at(&svg, "unpaint", 1.0).fill;
    //Assert: 0.8 -> 0 at the half; #0000ff -> #ff0000 a quarter in; #ff0000 -> #0000ff a quarter in.
    assert!(near(fade, 0.4), "{fade}");
    assert_eq!(paint, Some(Some(crate::Color::from_rgb(64, 0, 191))));
    assert_eq!(unpaint, Some(Some(crate::Color::from_rgb(191, 0, 64))));
}

#[test]
fn a_transform_attribute_standing_in_for_a_missing_keyframe_is_one_matrix() {
    //Arrange
    let svg = DrawingSvg::from_svg(r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100"><style>#r { animation: spin 4s linear; } @keyframes spin { to { transform: rotate(360deg); } }</style><rect id="r" width="5" height="5" transform="rotate(10)"/></svg>"##, &DrawingSvgOptions::default()).unwrap();
    //Act
    let angles: Vec<f64> = [0.0, 2.0].iter().map(|t| turned(&svg, "r", *t)).collect();
    //Assert: matrix(rotate 10) -> rotate(360deg) through the decomposition, the short way back:
    // 10 then 5 degrees (the documented approximation; a browser turns the long way, 10 -> 185).
    assert!(same_angle(angles[0], 10.0) && same_angle(angles[1], 5.0), "{angles:?}");
}
