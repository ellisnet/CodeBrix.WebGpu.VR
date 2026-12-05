//! Host tests of the VR side: the description is plain data that crosses threads, sampled
//! curves, a description made into a drawing (ids, tracks of every kind, bindings, camera,
//! layers), refusals with what to do, the clock (fixed, playback, cues, the end), replacement
//! keeping the clock, and the font set's per-thread registries and measuring services. The GPU
//! side (rendering only on change, pictures) is proven in tests/drawing_proofs.rs.

use std::sync::Arc;

use crate::animation::{EasingKind, PlaybackController, StepPosition, TrackLoopMode};
use crate::color::Color;
use crate::geometry::{PointF, RectangleF};
use crate::models::{AnimatedProperty, BindingMode, DrawingCamera};
use crate::shapes::{RectangleShapeOptions, ShapeOptions, TextShapeOptions};
use crate::text::{MeasureTextOptions, TextShapingMode};
use crate::vr::description::*;
use crate::vr::drawing::ids_of;
use crate::vr::{Drawing, DrawingEvent, FontSet, services};

fn doto() -> Option<Vec<u8>> {
    std::fs::read(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto/static/Doto-Regular.ttf")).ok()
}

fn key(time: f64, value: [f32; 4], easing: EasingDescription) -> KeyDescription {
    KeyDescription { time, value, easing }
}

fn rect(id: u32, x: f32) -> ElementDescription {
    ElementDescription::new(ElementKind::Rectangle { rect: RectangleF::new(x, 100.0, 50.0, 40.0), options: RectangleShapeOptions { is_filled: true, color: Some(Color::from_rgb(200, 80, 40)), ..RectangleShapeOptions::default() }, fill: None }).with_id(id)
}

/// A drawing of two layers: a box moved by a point track with a sampled curve, a circle faded by
/// a float track, a layer coloured by a colour track and hidden by a bool track; a camera; a
/// timeline with a stretch and a marker.
fn description() -> DrawingDescription {
    let mut back = LayerDescription::new("Back", Color::from_rgb(40, 40, 60));
    back.elements.push(rect(1, 0.0));
    back.elements.push(ElementDescription::new(ElementKind::Circle { center: PointF::new(400.0, 300.0), radius: 50.0, options: ShapeOptions { stroke_thickness: 2.0, color: Some(Color::from_rgb(90, 160, 240)), is_filled: true }, fill: None }).with_id(2));
    let front = LayerDescription::new("Front", Color::from_rgb(250, 250, 250));
    DrawingDescription {
        calibration_size: (800, 600),
        layers: vec![back, front],
        curves: vec![SampledCurve::sample(|t| t * t)],
        tracks: vec![
            TrackDescription { kind: TrackKind::Point, loop_mode: TrackLoopMode::Hold, keys: vec![key(0.0, [0.0, 0.0, 0.0, 0.0], EasingDescription::Kind(EasingKind::Linear)), key(2.0, [400.0, 0.0, 0.0, 0.0], EasingDescription::Sampled(0))] },
            TrackDescription { kind: TrackKind::Float, loop_mode: TrackLoopMode::Hold, keys: vec![key(0.0, [1.0; 4], EasingDescription::Kind(EasingKind::Linear)), key(1.0, [0.0; 4], EasingDescription::CubicBezier(0.25, 0.1, 0.25, 1.0))] },
            TrackDescription { kind: TrackKind::Color, loop_mode: TrackLoopMode::Loop, keys: vec![key(0.0, [255.0, 0.0, 0.0, 255.0], EasingDescription::Hold), key(1.0, [0.0, 0.0, 255.0, 255.0], EasingDescription::Steps(2, StepPosition::End))] },
            TrackDescription { kind: TrackKind::Bool, loop_mode: TrackLoopMode::Hold, keys: vec![key(0.0, [1.0; 4], EasingDescription::Kind(EasingKind::Linear)), key(3.0, [0.0; 4], EasingDescription::Hold)] },
        ],
        bindings: vec![
            BindingDescription::Track { target: TargetDescription::Element(1), property: AnimatedProperty::Position, track: 0, mode: BindingMode::Replace },
            BindingDescription::Track { target: TargetDescription::Element(2), property: AnimatedProperty::Opacity, track: 1, mode: BindingMode::Replace },
            BindingDescription::Track { target: TargetDescription::Layer("Front".into()), property: AnimatedProperty::Color, track: 2, mode: BindingMode::Replace },
            BindingDescription::Track { target: TargetDescription::Layer("Back".into()), property: AnimatedProperty::IsVisible, track: 3, mode: BindingMode::Replace },
        ],
        camera: Some(DrawingCamera::default()),
        timeline: Some(TimelineDescription { duration: 4.0, frames_per_second: 30.0, cues: vec![CueDescription { name: "intro".into(), start: 0.5, end: 1.5, easing: EasingDescription::Kind(EasingKind::Linear) }, CueDescription { name: "flash".into(), start: 2.0, end: 2.0, easing: EasingDescription::Kind(EasingKind::Linear) }] }),
        ..DrawingDescription::default()
    }
}

#[test]
fn a_description_and_its_resources_cross_threads() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<DrawingDescription>();
    send_sync::<DrawingResources>();
    send_sync::<FontSet>();
    let d = description();
    let moved = std::thread::spawn(move || d).join().unwrap();
    assert_eq!(moved, description());
}

#[test]
fn a_sampled_curve_is_its_function_at_the_samples_and_a_line_between_them() {
    //Arrange
    let c = SampledCurve::sample(|t| t * t);
    //Act + Assert
    assert_eq!(c.samples.len(), CURVE_SAMPLES);
    assert_eq!(c.evaluate(0.0), 0.0);
    assert!((c.evaluate(1.0) - 1.0).abs() < 1e-6);
    assert!((c.evaluate(0.5) - 0.25).abs() < 1e-4, "{}", c.evaluate(0.5));
    let between = (100.5 / 255.0f64).max(0.0);
    let expected = ((100.0f64 / 255.0).powi(2) + (101.0f64 / 255.0).powi(2)) / 2.0;
    assert!((c.evaluate(between) - expected).abs() < 1e-6);
    assert_eq!(c.evaluate(-3.0), 0.0, "clamped below");
    assert!((c.evaluate(7.0) - 1.0).abs() < 1e-6, "clamped above");
}

#[test]
fn a_description_becomes_a_drawing_whose_bindings_follow_its_time() {
    //Arrange
    let mut drawing = Drawing::new(&description(), &DrawingResources::default(), &FontSet::new()).unwrap();
    //Act
    drawing.set_time(0.0);
    let at0 = drawing.element_bounds(1).unwrap();
    drawing.set_time(1.0);
    let at1 = drawing.element_bounds(1).unwrap();
    let faded = drawing.element(2).unwrap().opacity();
    drawing.set_time(2.0);
    let at2 = drawing.element_bounds(1).unwrap();
    //Assert: the sampled t*t curve of the segment arriving at 2 s takes the box a quarter of the
    // way at 1 s.
    assert_eq!(ids_of(&drawing).len(), 2);
    assert!((at0.x - 0.0).abs() < 0.01, "{at0:?}");
    assert!((at1.x - 100.0).abs() < 0.5, "{at1:?}");
    assert!((at2.x - 400.0).abs() < 0.01, "{at2:?}");
    assert!(faded < 0.01, "the circle has faded out by 1 s ({faded})");
    drawing.set_time(3.5);
    assert!(!drawing.session().get_layer("Back").unwrap().is_visible(), "the bool track hid the layer at 3 s");
}

#[test]
fn what_a_description_names_wrongly_is_refused_with_what_to_do() {
    let mut d = description();
    d.bindings.push(BindingDescription::Track { target: TargetDescription::Element(9), property: AnimatedProperty::Opacity, track: 1, mode: BindingMode::Replace });
    let unknown = Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err();
    assert!(unknown.contains("element 9"), "{unknown}");
    let mut d = description();
    d.bindings.push(BindingDescription::Track { target: TargetDescription::Element(1), property: AnimatedProperty::Opacity, track: 12, mode: BindingMode::Replace });
    assert!(Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err().contains("track 12"));
    let mut d = description();
    d.layers[1].elements.push(rect(1, 5.0));
    assert!(Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err().contains("id 1"));
    let mut d = description();
    d.layers[1].name = "Back".into();
    assert!(Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err().contains("Two layers"));
    let mut d = description();
    d.layers[0].elements.push(ElementDescription::new(ElementKind::Image { image: 3, destination: RectangleF::new(0.0, 0.0, 10.0, 10.0), options: Default::default() }));
    assert!(Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err().contains("picture 3"));
    let mut d = description();
    d.tracks[0].keys[0].easing = EasingDescription::Sampled(5);
    assert!(Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap_err().contains("curve 5"));
}

#[test]
fn a_playback_clock_advances_by_the_scene_step_reports_cues_and_its_end() {
    //Arrange
    let mut drawing = Drawing::new(&description(), &DrawingResources::default(), &FontSet::new()).unwrap();
    let mut playback = PlaybackController::with_duration(3.0, 30.0).unwrap();
    playback.play();
    drawing.set_playback(Some(playback));
    //Act: frames of 0.1 s
    let mut events = Vec::new();
    let mut times = Vec::new();
    for _ in 0..40 {
        times.push(drawing.advance(0.1));
        events.extend(drawing.take_events());
    }
    //Assert
    assert!((times[9] - 1.0).abs() < 1e-9, "{}", times[9]);
    assert!((times[39] - 3.0).abs() < 1e-9, "stops at the end ({})", times[39]);
    assert!(events.contains(&DrawingEvent::CueEntered("intro".into())), "{events:?}");
    assert!(events.contains(&DrawingEvent::CueLeft("intro".into())), "{events:?}");
    assert_eq!(events.iter().filter(|e| **e == DrawingEvent::PlaybackEnded).count(), 1, "{events:?}");
    let entered = events.iter().position(|e| *e == DrawingEvent::CueEntered("intro".into())).unwrap();
    let left = events.iter().position(|e| *e == DrawingEvent::CueLeft("intro".into())).unwrap();
    assert!(entered < left);
    //Act: paused, a seek is a command to the clock
    let p = drawing.playback_mut().unwrap();
    p.pause();
    p.seek(1.25);
    assert_eq!(drawing.advance(0.5), 1.25, "paused: the scene step adds nothing");
}

#[test]
fn a_fixed_clock_does_not_move_and_a_replacement_keeps_the_clock() {
    let mut drawing = Drawing::new(&description(), &DrawingResources::default(), &FontSet::new()).unwrap();
    drawing.set_time(1.0);
    assert_eq!(drawing.advance(5.0), 1.0);
    assert!(drawing.needs_render(256, 256), "never rendered");
    let mut d = description();
    d.layers[0].elements[0] = rect(1, 50.0);
    drawing.replace(&d, &DrawingResources::default()).unwrap();
    assert_eq!(drawing.time(), 1.0);
    // The position track moves the box from where the new description puts it (x 50): by 100 at
    // 1 s.
    assert!((drawing.element_bounds(1).unwrap().x - 150.0).abs() < 0.5);
    // A failed replacement keeps the drawing as it was.
    d.layers[0].elements.push(rect(1, 0.0));
    assert!(drawing.replace(&d, &DrawingResources::default()).is_err());
    assert!(drawing.element_bounds(1).is_some());
}

#[test]
fn a_font_set_makes_one_registry_per_thread_and_measures_as_text_is_drawn() {
    let Some(bytes) = doto() else {
        eprintln!("SKIPPED: the repository's Doto test font is not here");
        return;
    };
    //Arrange
    let mut fonts = FontSet::new();
    let family = fonts.add(bytes, None, &[]).unwrap();
    //Act
    let a = fonts.registry();
    let b = fonts.registry();
    let width = services::measure_text(&fonts, "PANEL 42", 40.0, &MeasureTextOptions::default()).unwrap();
    let elsewhere = {
        let fonts = fonts.clone();
        std::thread::spawn(move || services::measure_text(&fonts, "PANEL 42", 40.0, &MeasureTextOptions::default()).unwrap()).join().unwrap()
    };
    let mut d = DrawingDescription { calibration_size: (800, 200), ..DrawingDescription::default() };
    let mut layer = LayerDescription::new("Text", Color::from_rgb(255, 255, 255));
    layer.elements.push(ElementDescription::new(ElementKind::Text { text: "PANEL 42".into(), origin: PointF::new(10.0, 100.0), size: 40.0, options: TextShapeOptions::default(), fill: None, shaping: TextShapingMode::WholeParagraph }).with_id(7));
    d.layers.push(layer);
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &fonts).unwrap();
    let drawn = match drawing.element(7).unwrap().kind() {
        crate::shapes::ShapeKind::Text(t) => t.width(),
        _ => panic!("element 7 is text"),
    };
    let laid = services::layout_text(&fonts, "PANEL 42 PANEL 42 PANEL 42", 40.0, None, None).unwrap();
    //Assert
    assert_eq!(family, "Doto");
    assert_eq!(a, b, "the same registry on one thread");
    assert!(width > 100.0, "{width}");
    assert_eq!(width, elsewhere, "the same numbers on another thread");
    assert!((width - drawn).abs() < 0.01, "measured {width}, drawn {drawn}");
    assert!(laid.line_count() >= 1);
    assert!(services::missing_characters(&fonts, "PANEL \u{1F600}", None).unwrap().len() == 1);
    let bad = FontSet::new().clone().add(vec![1, 2, 3], None, &[]).unwrap_err();
    assert!(!bad.is_empty());
    let _ = Arc::new(fonts);
}

// ---- the native additions that close the 2D gaps (CBDS 1.1)

#[test]
fn particles_in_a_group_are_made_again_at_each_time_and_keep_their_id_and_bindings() {
    let mut system = crate::planes::DrawingParticleSystem::new(5);
    let mut emitter = crate::planes::DrawingParticleEmitter::new();
    emitter.set_rate(50.0).unwrap();
    emitter.set_speed(100.0);
    system.add_emitter(emitter);
    let dots = ElementDescription::new(ElementKind::Particles { system, softness: Some(1.0), falloff: false }).with_id(9);
    let mut d = DrawingDescription::default();
    let mut layer = LayerDescription::new("L", Color::from_rgb(255, 255, 255));
    layer.elements.push(ElementDescription::new(ElementKind::Group { color: None, children: vec![dots] }).with_id(8));
    d.layers.push(layer);
    d.tracks.push(TrackDescription { kind: TrackKind::Float, loop_mode: TrackLoopMode::Hold, keys: vec![key(0.0, [1.0, 0.0, 0.0, 0.0], EasingDescription::Kind(EasingKind::Linear)), key(2.0, [0.0, 0.0, 0.0, 0.0], EasingDescription::Kind(EasingKind::Linear))] });
    d.bindings.push(BindingDescription::Track { target: TargetDescription::Element(9), property: AnimatedProperty::Opacity, track: 0, mode: BindingMode::Replace });
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &FontSet::new()).unwrap();
    let count_at = |drawing: &mut Drawing, t: f64| {
        drawing.set_time(t);
        let e = drawing.element(9).expect("the dots keep their id");
        let n = match e.kind() {
            crate::shapes::ShapeKind::Particles(p) => p.particles.len(),
            k => panic!("{k:?}"),
        };
        (n, e.opacity())
    };
    let (early, a) = count_at(&mut drawing, 0.2);
    let (later, b) = count_at(&mut drawing, 1.5);
    assert!(later > early, "the system was evaluated again inside the group: {early} then {later}");
    assert!((a - 0.9).abs() < 1e-4 && (b - 0.25).abs() < 1e-4, "the opacity binding still drives the re-made dots: {a} {b}");
}

#[test]
fn an_angled_wipe_and_an_iris_weigh_pixels_by_their_edges_and_a_smooth_band_by_a_smoothstep() {
    use crate::planes::{DrawingTransition, DrawingTransitionDirection, DrawingWipeProfile};
    let (w, h) = (8u32, 4u32);
    let from = vec![0u8, 0, 0, 255].repeat((w * h) as usize);
    let to = vec![255u8, 255, 255, 255].repeat((w * h) as usize);
    let mut out = vec![0u8; (w * h * 4) as usize];
    // angle 0 = a left-to-right wipe: at 0.5 the left half is the incoming frame
    DrawingTransition::angled_wipe(0.0, 0.0, DrawingWipeProfile::Linear).unwrap().apply_bytes(&from, &to, &mut out, w, h, 0.5).unwrap();
    assert_eq!((out[0], out[(3 * 4) as usize], out[(4 * 4) as usize]), (255, 255, 0));
    // the iris at the centre: the middle first
    DrawingTransition::iris(crate::PointF::new(4.0, 2.0), 0.0, DrawingWipeProfile::Linear).unwrap().apply_bytes(&from, &to, &mut out, w, h, 0.3).unwrap();
    let at = |x: u32, y: u32| out[((y * w + x) * 4) as usize];
    assert_eq!((at(4, 2), at(0, 0)), (255, 0));
    // a smooth band: the planes' linear weight w becomes w w (3 - 2 w)
    let linear = DrawingTransition::wipe_with_profile(DrawingTransitionDirection::Right, 8.0, DrawingWipeProfile::Linear).unwrap();
    let smooth = DrawingTransition::wipe_with_profile(DrawingTransitionDirection::Right, 8.0, DrawingWipeProfile::Smooth).unwrap();
    let (mut l, mut s) = (vec![0u8; out.len()], vec![0u8; out.len()]);
    linear.apply_bytes(&from, &to, &mut l, w, h, 0.5).unwrap();
    smooth.apply_bytes(&from, &to, &mut s, w, h, 0.5).unwrap();
    let lw = f64::from(l[(2 * 4) as usize]) / 255.0;
    let expected = (lw * lw * (3.0 - 2.0 * lw) * 255.0).round();
    assert!((f64::from(s[(2 * 4) as usize]) - expected).abs() <= 1.0, "{lw} -> {} (expected {expected})", s[8]);
    assert!(DrawingTransition::angled_wipe(f32::NAN, 0.0, DrawingWipeProfile::Linear).is_err());
    assert!(DrawingTransition::iris(crate::PointF::new(0.0, 0.0), -1.0, DrawingWipeProfile::Linear).is_err());
}

#[test]
fn brush_tips_from_levels_morphs_from_pairs_and_ownership_from_owners_check_what_they_are_given() {
    use crate::strokes::{BrushStrokeMorph, BrushStrokeRecord, BrushStrokeSet, BrushTips, StrokePair};
    // tips: 2 x 2, one tip: levels 2x2 and 1x1, two bytes a texel
    assert!(BrushTips::from_levels((2, 2), 1, vec![vec![255; 8], vec![255; 2]]).is_ok());
    assert!(BrushTips::from_levels((2, 2), 1, vec![vec![255; 8]]).unwrap_err().contains("mip levels"));
    assert!(BrushTips::from_levels((3, 2), 1, vec![]).is_err());
    let set = |n: usize| BrushStrokeSet::new((0..n).map(|i| BrushStrokeRecord::new(crate::PointF::new(i as f32 * 10.0, 0.0), 8.0, 2.0, 0.0, Color::from_rgb(1, 2, 3))).collect()).unwrap();
    let pairs = vec![StrokePair { from: Some(0), to: Some(1) }, StrokePair { from: Some(1), to: None }, StrokePair { from: None, to: Some(0) }];
    assert_eq!(BrushStrokeMorph::from_pairs(&set(2), &set(2), pairs, 3).unwrap().len(), 3);
    assert!(BrushStrokeMorph::from_pairs(&set(2), &set(2), vec![StrokePair { from: Some(0), to: Some(0) }, StrokePair { from: Some(0), to: Some(1) }], 0).unwrap_err().contains("two pairs"));
    assert!(BrushStrokeMorph::from_pairs(&set(1), &set(1), vec![StrokePair { from: Some(5), to: None }], 0).unwrap_err().contains("has 1 strokes"));
    assert!(BrushStrokeMorph::from_pairs(&set(1), &set(1), vec![StrokePair { from: None, to: None }], 0).is_err());
    let options = crate::shapes::OwnershipShapeOptions::default();
    let place = RectangleF::new(0.0, 0.0, 10.0, 10.0);
    assert!(crate::shapes::OwnershipShape::from_owners((2, 1), &[0, -1], 1, &[Color::from_rgb(9, 9, 9)], place, options.clone()).is_ok());
    assert!(crate::shapes::OwnershipShape::from_owners((2, 1), &[0, 3], 1, &[Color::from_rgb(9, 9, 9)], place, options.clone()).is_err());
    assert!(crate::shapes::OwnershipShape::from_owners((2, 2), &[0, 0], 1, &[Color::from_rgb(9, 9, 9)], place, options).is_err());
}

#[test]
fn a_text_block_piece_draws_the_cluster_range_csharp_asks_for() {
    let Some(bytes) = doto() else { return };
    let mut fonts = FontSet::new();
    fonts.add(bytes, None, &[]).unwrap();
    let registry = fonts.registry();
    let laid = crate::text::TextLayoutEngine::layout(&registry, "ABCDEF", 40.0, None, None).unwrap();
    let whole = crate::shapes::TextBlockShape::new(laid.clone(), 0.0, 0.0, None).unwrap();
    let piece = whole.clone().with_cluster_range(2, 1);
    let rest = whole.clone().with_cluster_range(4, -1);
    let past = whole.with_cluster_range(10, 3);
    assert_eq!((piece.first_cluster(), piece.cluster_count()), (2, 1));
    assert_eq!((rest.first_cluster(), rest.cluster_count()), (4, 2));
    assert_eq!((past.first_cluster(), past.cluster_count()), (6, 0));
}

#[test]
fn an_svg_documents_clock_scales_loops_holds_and_can_be_its_own() {
    let markup = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect id="r" width="10" height="10"><animate attributeName="opacity" from="0" to="1" dur="2s" repeatCount="2"/></rect></svg>"#;
    let svg = std::sync::Arc::new(crate::svg::DrawingSvg::from_svg(markup, &crate::svg::DrawingSvgOptions::default()).unwrap());
    assert_eq!(svg.animation_duration(), Some(4.0));
    let indefinite = crate::svg::DrawingSvg::from_svg(&markup.replace("repeatCount=\"2\"", "repeatCount=\"indefinite\""), &crate::svg::DrawingSvgOptions::default()).unwrap();
    assert_eq!(indefinite.animation_duration(), None);
    let mut shape = crate::svg::DrawingSvgShape::new(svg, RectangleF::new(0.0, 0.0, 10.0, 10.0), crate::svg::DrawingSvgAspect::Meet);
    shape.document_time_scale = 2.0;
    shape.document_time_offset = 1.0;
    assert_eq!(shape.document_time(2.0), 2.0);
    shape.loop_document_animations = true;
    assert_eq!(shape.document_time(4.0), 2.0, "(4 - 1) x 2 = 6, wrapped over 4");
    shape.clock = Some(1.5);
    assert_eq!(shape.document_time(100.0), 1.0, "its own clock, whatever the drawing's");
    shape.document_time_hold = Some(0.25);
    assert_eq!(shape.document_time(100.0), 0.25);
}

#[test]
fn a_swaying_fall_from_its_drawn_parameters_poses_as_the_one_that_drew_them() {
    use crate::formations::{FormationPose, IArrivalPath, SwayingFallArrival};
    let mut random = crate::planes::DrawingRandom::new(42);
    let drawn = SwayingFallArrival::new(&mut random, FormationPose::at(100.0, 200.0), 3.0, -40.0, None).unwrap();
    let p = [drawn.sink_speed, drawn.sway, drawn.swing_period, drawn.bob, drawn.rock, drawn.spin, drawn.flip_rate, drawn.flip_phase, drawn.drift, drawn.flutter, drawn.flutter_rate, drawn.phase];
    let again = SwayingFallArrival::from_parameters(FormationPose::at(100.0, 200.0), drawn.start_time(), 3.0, p, None).unwrap();
    for t in [drawn.start_time(), 1.0, 2.0, 2.9] {
        assert_eq!(drawn.get_pose_at(t), again.get_pose_at(t));
    }
    assert!(SwayingFallArrival::from_parameters(FormationPose::at(0.0, 0.0), 0.0, 1.0, [f64::NAN; 12], None).is_err());
}

#[test]
fn an_output_pixel_stroke_is_expanded_in_output_pixels() {
    use crate::paths::{PathStrokeCap, PathStrokeJoin, PathStrokeStyle, PathStrokeStyleOptions, StrokeWidthMode};
    let style = PathStrokeStyle::new(3.0, PathStrokeStyleOptions { cap: PathStrokeCap::Butt, join: PathStrokeJoin::Miter, width_mode: StrokeWidthMode::OutputPixels, ..PathStrokeStyleOptions::default() }).unwrap();
    assert!(style.is_fixed_width());
    let layers: Vec<crate::models::DrawingLayer> = Vec::new();
    let reports = std::cell::RefCell::new(Default::default());
    let ctx = crate::shapes::EncodeContext { time: 0.0, area: kurbo::Rect::new(0.0, 0.0, 1.0, 1.0), scene_rotation: 0.0, layers: &layers, drawing: kurbo::Affine::scale(4.0), reports: &reports, pixel_ratio: 2.0, cull: None };
    assert_eq!(ctx.stroke_reference(Some(&style)), kurbo::Affine::IDENTITY, "one output pixel, whatever the drawing's scale or the pixel ratio");
}
