//! Tests of the CBDS reader: the committed fixtures (tests/assets/cbds, written by the managed side's
//! `CbdsFixtureTests`) read field by field against the C# drawings (`CbdsDrawings.cs`), built into drawings with the
//! repository's test fonts, and malformed blobs - truncated, corrupted, inconsistent - refused without a panic.

use std::path::PathBuf;

use super::*;
use crate::animation::EasingKind;
use crate::models::{AnimatedProperty, BindingMode};
use crate::vr::{Drawing, FontSet};
use crate::vr::description::{AnchorDescription, ArrivalPathDescription};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/cbds")
}

fn blob(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(format!("{name}.cbds"))).expect("a committed CBDS fixture")
}

const NAMES: [&str; 13] = ["basic-shapes", "tracks-camera-timeline", "pictures-effects-transition", "text-trains-staggers", "noise-brushstrokes", "looks-water-safe-areas", "svg-lottie-captions", "formations", "iris-morphs-pieces", "angled-wipe", "live-ownership", "per-cluster-text", "svg-external-documents"];

fn no_resolver(slot: &ResourceSlot) -> Result<ResolvedResource, CbdsError> {
    Err(CbdsError::new(format!("handle {} is not embedded", slot.handle)))
}

/// The repository's test fonts as the fixtures name them (Roboto first, then Open Sans).
fn fonts() -> FontSet {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts");
    let mut set = FontSet::new();
    for file in ["Roboto/Roboto-Regular.ttf", "OpenSans/OpenSans-Regular.ttf"] {
        set.add(std::fs::read(assets.join(file)).expect("the repository's test fonts"), None, &[]).unwrap();
    }
    set
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn every_fixture_reads_and_builds_into_a_drawing() {
    let fonts = fonts();
    for name in NAMES {
        let d = read_with_fonts(&blob(name), &fonts, &no_resolver).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(d.minor_version, 2);
        assert_eq!(d.description.calibration_size, (1280, 720), "{name}");
        let requested: Vec<&str> = d.fonts.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(requested[..2], ["Roboto", "Open Sans"], "{name}");
        Drawing::new(&d.description, &d.resources, &fonts).unwrap_or_else(|e| panic!("{name} does not build: {e}"));
    }
}

#[test]
fn basic_shapes_reads_field_by_field() {
    let d = read(&blob("basic-shapes")).unwrap();
    let desc = &d.description;
    assert_eq!(desc.background, Color::from_rgb(24, 28, 40));
    assert_eq!(desc.layers.len(), 2);
    let back = &desc.layers[0];
    assert_eq!(back.name, "back");
    assert_eq!(back.color, Color::from_rgb(90, 160, 255));
    assert_eq!(back.elements.len(), 6);
    assert_eq!(back.elements.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    match &back.elements[0].kind {
        ElementKind::Rectangle { rect, options, fill } => {
            assert_eq!((rect.x, rect.y, rect.width, rect.height), (60.0, 60.0, 360.0, 220.0));
            assert!(close(options.corner_radius, 28.0));
            assert!(matches!(fill, Some(ShapeFill::Linear(_))));
        }
        k => panic!("element 1 is {k:?}"),
    }
    match &back.elements[1].kind {
        ElementKind::Circle { center, radius, fill, .. } => {
            assert_eq!((center.x, center.y, *radius), (640.0, 170.0, 110.0));
            assert!(matches!(fill, Some(ShapeFill::Radial(_))));
        }
        k => panic!("element 2 is {k:?}"),
    }
    match &back.elements[2].kind {
        ElementKind::Ellipse { radius_x, radius_y, options, .. } => {
            assert_eq!((*radius_x, *radius_y, options.stroke_thickness), (180.0, 90.0, 10.0));
            assert_eq!(options.color, Some(Color::from_rgb(120, 230, 160)));
            assert!(!options.is_filled);
        }
        k => panic!("element 3 is {k:?}"),
    }
    match &back.elements[5].kind {
        ElementKind::Polyline { points, options, .. } => {
            assert_eq!(points.len(), 6);
            assert!(options.is_closed && options.is_filled);
        }
        k => panic!("element 6 is {k:?}"),
    }
    let front = &desc.layers[1];
    match &front.elements[0].kind {
        ElementKind::Path { stroke: Some(s), stroke_color, trim, .. } => {
            assert!(close(s.width(), 10.0));
            assert_eq!(*stroke_color, Some(Color::from_rgb(160, 220, 255)));
            assert_eq!(*trim, (0.0, 1.0, 0.0));
        }
        k => panic!("element 7 is {k:?}"),
    }
    let star = &front.elements[1];
    assert!(close(star.transform.rotation(), 15.0) && close(star.transform.scale_x(), 1.2));
    assert_eq!((star.transform.translation().x, star.transform.translation().y), (200.0, 590.0));
    let shadow = star.effects.expect("the star's drop shadow");
    assert!(close(shadow.shadow_blur_radius(), 6.0));
    match &front.elements[2].kind {
        ElementKind::Text { text, size, fill, options, .. } => {
            assert_eq!(text, "CBDS 1.0");
            assert_eq!(*size, 96.0);
            assert!(fill.is_some());
            assert_eq!(options.family_name.as_deref(), Some("Roboto"));
        }
        k => panic!("element 9 is {k:?}"),
    }
    // the freehand stroke crosses as a round-capped path in the layer's colour
    match &front.elements[4].kind {
        ElementKind::Path { stroke: Some(_), stroke_color: None, fill_color: None, .. } => {}
        k => panic!("element 11 is {k:?}"),
    }
}

#[test]
fn tracks_camera_timeline_reads_its_tracks_bindings_and_timeline() {
    let d = read(&blob("tracks-camera-timeline")).unwrap();
    let desc = &d.description;
    // the custom smoothstep curve crossed sampled at 256 points
    assert_eq!(desc.curves.len(), 1);
    assert_eq!(desc.curves[0].samples.len(), 256);
    assert!(close(desc.curves[0].evaluate(0.5) as f32, 0.5));
    assert!(close(desc.curves[0].evaluate(0.25) as f32, 0.15625));
    let point = &desc.tracks[0];
    assert_eq!(point.kind, TrackKind::Point);
    assert_eq!(point.loop_mode, crate::animation::TrackLoopMode::PingPong);
    assert_eq!(point.keys[1].value[..2], [1120.0, 200.0]);
    assert_eq!(point.keys[1].easing, EasingDescription::Sampled(0));
    let colour = desc.tracks.iter().find(|t| t.kind == TrackKind::Color).unwrap();
    assert_eq!(colour.keys[0].value, [255.0, 80.0, 80.0, 255.0]);
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::Track { target: TargetDescription::Element(1), property: AnimatedProperty::Position, mode: BindingMode::Replace, .. })));
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::AlongPath { options, .. } if options.orient_to_path)));
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::Track { target: TargetDescription::Camera, property: AnimatedProperty::Scale, .. })));
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::Track { property: AnimatedProperty::TrimEnd, .. })));
    let eased = desc.tracks.iter().find(|t| t.keys.iter().any(|k| k.easing == EasingDescription::Kind(EasingKind::CubicInOut))).unwrap();
    assert_eq!(eased.kind, TrackKind::Float);
    assert!(desc.camera.is_some());
    assert_eq!(desc.layers[1].parallax, 0.0);
    let timeline = desc.timeline.as_ref().expect("the debug overlay's timeline");
    assert_eq!((timeline.duration, timeline.frames_per_second), (3.0, 30.0));
    assert_eq!(timeline.cues.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["intro", "arrive", "end"]);
    assert!(desc.debug_overlay.as_ref().is_some_and(|o| o.text_size == 22.0));
}

#[test]
fn pictures_effects_transition_reads_its_resources_mask_and_transition() {
    let d = read(&blob("pictures-effects-transition")).unwrap();
    assert_eq!(d.slots.len(), 5, "the checkerboard and the four sprite frames");
    assert!(d.slots.iter().all(|s| s.embedded && s.handle == 0 && s.kind == 1));
    assert_eq!((d.resources.images[0].width(), d.resources.images[0].height()), (64, 64));
    assert_eq!(d.resources.sprite_sheets.len(), 1);
    let one = &d.description.layers[0];
    match &one.elements[0].kind {
        ElementKind::Image { options, destination, .. } => {
            assert_eq!(options.sampling, crate::images::ImageSampling::Nearest);
            assert_eq!(destination.width, 256.0);
        }
        k => panic!("{k:?}"),
    }
    assert!(one.elements[2].effects.is_some_and(|e| close(e.glow_radius(), 18.0)));
    let two = &d.description.layers[1];
    assert!(matches!(two.mask, Some(MaskDescription::Inside(_))));
    assert!(matches!(two.elements[2].kind, ElementKind::Particles { ref system, .. } if system.emitters().len() == 1));
    let t = d.description.layer_transition.as_ref().expect("the wipe");
    assert_eq!((t.outgoing.as_str(), t.incoming.as_str()), ("one", "two"));
    assert!(matches!(t.progress, FractionDescription::Track(_)));
}

#[test]
fn text_trains_staggers_reads_its_text_block_stagger_and_train() {
    let d = read(&blob("text-trains-staggers")).unwrap();
    match &d.description.layers[0].elements[0].kind {
        ElementKind::TextBlock { runs, layout, origin, .. } => {
            assert_eq!(runs.len(), 3);
            assert_eq!(layout.max_width, Some(560.0));
            assert!(close(layout.line_spacing, 1.2));
            assert_eq!((origin.x, origin.y), (60.0, 60.0));
        }
        k => panic!("{k:?}"),
    }
    match &d.description.layers[0].elements[1].kind {
        ElementKind::TextBlock { color, look: Some(look), .. } => {
            assert_eq!(*color, Some(Color::from_rgb(20, 60, 160)), "the outline's colour");
            assert!(look.stroke.as_ref().is_some_and(|s| close(s.width(), 3.0)));
            assert_eq!(look.fill_color, Some(Color::from_rgb(255, 210, 80)));
            assert_eq!(look.reveal_count, 12.0);
            assert_eq!(look.reveal_unit, crate::text::TextUnit::Character);
        }
        k => panic!("the outlined block is {k:?}"),
    }
    assert!(matches!(&d.description.layers[0].elements[0].kind, ElementKind::TextBlock { look: None, .. }));
    let staggered = d.description.bindings.iter().filter(|b| matches!(b, BindingDescription::Track { property: AnimatedProperty::Opacity, .. })).count();
    assert_eq!(staggered, 6, "the stagger crosses as one opacity track per box (plus position and scale)");
    match d.description.bindings.iter().find(|b| matches!(b, BindingDescription::Train { .. })) {
        Some(BindingDescription::Train { elements, options, .. }) => {
            assert_eq!(elements.len(), 5);
            assert_eq!(options.spacing, 50.0);
            assert!(!options.anchor_at_center);
        }
        _ => panic!("no train"),
    }
}

// ---- malformed blobs

#[test]
fn every_truncation_of_every_fixture_is_refused_without_a_panic() {
    for name in NAMES {
        let b = blob(name);
        for len in 0..b.len() {
            assert!(read(&b[..len]).is_err(), "{name} truncated to {len} bytes was accepted");
        }
    }
}

#[test]
fn corrupted_bytes_never_panic() {
    // A fixed-seed generator: every byte position of every fixture's records, tables and strings overwritten with
    // 0x00 and 0xFF (and 0x7F, 0x80 at every fourth), 512 evenly spaced positions of the BLOB section (pictures and
    // documents, whose parsers must refuse damage too), plus random multi-byte corruptions. Each read must return (an
    // error or a description), never panic or hang.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for name in NAMES {
        let b = blob(name);
        let (entry, blob_at) = section(&b, "BLOB");
        let blob_len = u32::from_le_bytes(b[entry + 20..entry + 24].try_into().unwrap()) as usize;
        let in_blob = |at: usize| at >= blob_at && at < blob_at + blob_len;
        let mut positions: Vec<usize> = (0..b.len()).filter(|at| !in_blob(*at)).collect();
        positions.extend((0..512).map(|k| blob_at + k * blob_len / 512).filter(|at| in_blob(*at)));
        for at in positions {
            let values: &[u8] = if at % 4 == 0 { &[0x00, 0xFF, 0x7F, 0x80] } else { &[0x00, 0xFF] };
            for &v in values {
                let mut c = b.clone();
                c[at] = v;
                let _ = read(&c);
            }
        }
        for _ in 0..2000 {
            let mut c = b.clone();
            for _ in 0..1 + (next() % 8) {
                let at = (next() as usize) % c.len();
                c[at] = next() as u8;
            }
            let _ = read(&c);
        }
    }
}

fn set_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn section(b: &[u8], tag: &str) -> (usize, usize) {
    let count = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    for i in 0..count {
        let e = 32 + i * 24;
        if &b[e..e + 4] == tag.as_bytes() {
            return (e, u32::from_le_bytes(b[e + 16..e + 20].try_into().unwrap()) as usize);
        }
    }
    panic!("no {tag}");
}

#[test]
fn malformed_headers_and_tables_are_refused_with_what_is_wrong() {
    let good = blob("basic-shapes");
    let error = |b: &[u8]| read(b).err().map(|e| e.to_string()).unwrap_or_default();
    let mut b = good.clone();
    b[0] = b'X';
    assert!(error(&b).contains("does not start with"));
    let mut b = good.clone();
    b[4] = 2;
    assert!(error(&b).contains("major version 1"));
    let mut b = good.clone();
    set_u32(&mut b, 16, 12);
    assert!(error(&b).contains("header says"));
    let mut b = good.clone();
    let (entry, _) = section(&b, "ELEM");
    set_u32(&mut b, entry + 16, u32::MAX - 8);
    assert!(error(&b).contains("lies outside"));
    let mut b = good.clone();
    let (entry, _) = section(&b, "LAYR");
    b[entry..entry + 4].copy_from_slice(b"XXXX");
    assert!(error(&b).contains("section LAYR is missing"));
}

#[test]
fn inconsistent_records_are_refused_with_what_is_wrong() {
    let good = blob("basic-shapes");
    let error = |b: &[u8]| read(b).err().map(|e| e.to_string()).unwrap_or_default();
    let (_, elem) = section(&good, "ELEM");
    // an unknown element kind
    let mut b = good.clone();
    set_u32(&mut b, elem + 4, 99);
    assert!(error(&b).contains("element kind 99"));
    // a payload index past its table
    let mut b = good.clone();
    set_u32(&mut b, elem + 8, 1000);
    assert!(error(&b).contains("KREC 1000"));
    // a layer whose element range names the other layer's elements: an element named twice
    let mut b = good.clone();
    let (_, layr) = section(&b, "LAYR");
    set_u32(&mut b, layr + 108 + 84, 0);
    assert!(error(&b).contains("named by two places"));
    // an enum value outside the C# enum
    let mut b = good.clone();
    set_u32(&mut b, elem + 48, 77);
    assert!(error(&b).contains("SessionBlendMode"));
    // a string past STRG
    let mut b = good.clone();
    set_u32(&mut b, layr, 1 << 20);
    assert!(error(&b).contains("runs past STRG"));
}

#[test]
fn a_picture_that_is_not_embedded_is_asked_of_the_resolver() {
    let mut b = blob("pictures-effects-transition");
    let (_, rsrc) = section(&b, "RSRC");
    // slot 0: not embedded any more (count 0), handle 42
    b[rsrc + 8..rsrc + 16].copy_from_slice(&42u64.to_le_bytes());
    set_u32(&mut b, rsrc + 28, 0);
    assert!(read(&b).is_err());
    let d = read_with(&b, &|slot| {
        assert_eq!(slot.handle, 42);
        Ok(ResolvedResource::Picture(ImageSource::from_rgba(&vec![255; 64 * 64 * 4], 64, 64)?))
    })
    .unwrap();
    assert!(!d.slots[0].embedded);
    assert!(read_with(&b, &|_| Ok(ResolvedResource::Picture(ImageSource::from_rgba(&[0; 4], 1, 1)?))).unwrap_err().to_string().contains("resolved picture is 1 x 1"));
}

#[test]
fn noise_brushstrokes_reads_its_noise_strokes_sets_tips_anchors_and_pickup() {
    let d = read(&blob("noise-brushstrokes")).unwrap();
    let desc = &d.description;
    match &desc.layers[0].elements[0].kind {
        ElementKind::Noise { rect, kind, seed, frequency, options } => {
            assert_eq!((rect.x, rect.width), (40.0, 380.0));
            assert_eq!((*kind, *seed, *frequency), (crate::planes::DrawingNoiseKind::Gradient, 11, 0.012));
            assert_eq!((options.fill.octaves, options.fill.z), (4, Some(0.5)));
            assert_eq!(options.stops.len(), 3);
            assert_eq!(options.interpolation, crate::painting::ColorInterpolation::Srgb);
        }
        k => panic!("{k:?}"),
    }
    assert!(matches!(&desc.layers[0].elements[1].kind, ElementKind::Noise { options, .. } if options.interpolation == crate::painting::ColorInterpolation::LinearRgb));
    let brush = &desc.layers[1];
    match &brush.elements[0].kind {
        ElementKind::BrushStroke { length, options, fill, progress, .. } => {
            assert_eq!((*length, options.bend, *progress), (300.0, 0.25, 1.0));
            assert_eq!(options.color, Some(Color::from_rgb(190, 40, 50)));
            assert!(fill.is_none());
        }
        k => panic!("{k:?}"),
    }
    assert!(matches!(&brush.elements[1].kind, ElementKind::BrushStroke { fill: Some(_), options, .. } if options.color.is_none()));
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::Track { target: TargetDescription::Element(3), property: AnimatedProperty::Progress, .. })));
    match &brush.elements[2].kind {
        ElementKind::BrushStrokes { set, tips: Some(tips), pickup: Some(p), anchors, transition: None, options } => {
            let s = &d.resources.stroke_sets[*set];
            assert_eq!(s.records.len(), 96);
            assert_eq!((s.records[13].tip, s.records[13].seed, s.records[13].start), (1, 13, 0.2));
            let w = s.own_weights.as_ref().expect("own weights");
            assert_eq!((w[0], w[95]), (1.0, 64.0 / 255.0));
            let t = &d.resources.tips[*tips];
            assert_eq!((t.size, t.count, t.levels.len()), ((64, 32), 1, 7));
            assert_eq!((p.taps, p.own_weight), (3, 0.4));
            assert_eq!(d.resources.images[p.source].width(), 64);
            assert!(p.rules.as_ref().is_some_and(|r| r.palette.is_none() && r.broken.is_some_and(|b| b.hue == 18.0 && b.seed == 3)));
            assert!(anchors.is_empty());
            assert_eq!(options.head_softness, 0.2);
        }
        k => panic!("{k:?}"),
    }
    match &brush.elements[4].kind {
        ElementKind::BrushStrokes { anchors, options, .. } => {
            assert_eq!(anchors.len(), 2);
            assert!(matches!(anchors[1], AnchorDescription::FollowElement(6)));
            assert!(options.boil.is_some_and(|b| b.rate == 6.0 && b.seed == 9));
            assert!(options.flow.is_some_and(|f| f.seed == 4 && f.turn == 20.0));
        }
        k => panic!("{k:?}"),
    }
}

#[test]
fn looks_water_safe_areas_reads_its_frame_operations_finish_water_and_overlay() {
    let d = read(&blob("looks-water-safe-areas")).unwrap();
    let desc = &d.description;
    let ops = desc.layers[0].frame_operations.expect("the scene's frame operations");
    assert_eq!(ops.tone_curve, Some((0.4, 1.2)));
    assert!(ops.vignette.is_some_and(|v| v.center_x == 320.0 && v.minimum == 0.2));
    assert!(ops.bloom.is_some_and(|b| b.sigma == 6.0));
    assert!(ops.gamma.is_none());
    let finish = desc.layers[1].surface_finish.as_ref().expect("the painted layer's finish");
    assert_eq!((finish.relief, finish.gloss), (0.8, 0.3));
    assert!(finish.weave.is_some_and(|w| w.spacing == 4.0 && w.seed == 2));
    let refraction = desc.layers[2].refraction.as_ref().expect("the pool's water");
    assert_eq!(refraction.strength, 14.0);
    assert!(refraction.glints.is_some() && refraction.caustics.is_some_and(|c| c.seed == 3));
    match &refraction.source {
        crate::water::WaterSource::Ripples(f) => {
            assert_eq!(f.drops().len(), 2);
            assert!(f.rain().is_some_and(|r| r.rate == 3.0 && r.seed == 7));
            assert!(f.swell().is_some_and(|s| !s.waves.is_empty()));
            assert_eq!(f.options().wavelength, 22.0);
        }
        s => panic!("{s:?}"),
    }
    let reflection = desc.layers[3].reflection.as_ref().expect("the mirror");
    assert_eq!((reflection.line, reflection.gap, reflection.water_strength), (545.0, 4.0, 8.0));
    assert!(reflection.water.is_some());
    let overlay = desc.safe_area_overlay.as_ref().expect("the safe-area overlay");
    assert_eq!((overlay.outline_width(), overlay.duration), (3.0, Some(3.0)));
    assert_eq!(overlay.guide().name(), "both");
    assert_eq!(overlay.guide().parts().len(), 2);
    assert_eq!(overlay.guide().parts()[0].crops().len(), 1);
    assert!(overlay.guide().parts()[1].time_rule().is_some_and(|r| r.is_final_seconds()));
}

#[test]
fn a_guide_that_contains_itself_is_refused() {
    let mut b = blob("looks-water-safe-areas");
    let (_, sgde) = section(&b, "SGDE");
    let (_, u32s) = section(&b, "U32S");
    // the combined guide (written last, index 2) names its parts in U32S: point the first part at itself
    let first = u32::from_le_bytes(b[sgde + 2 * 68 + 60..sgde + 2 * 68 + 64].try_into().unwrap()) as usize;
    set_u32(&mut b, u32s + first * 4, 2);
    assert!(read(&b).unwrap_err().to_string().contains("contains itself"));
}

#[test]
fn svg_lottie_captions_reads_its_documents_parts_clocks_images_and_cues() {
    let fonts = fonts();
    let d = read_with_fonts(&blob("svg-lottie-captions"), &fonts, &no_resolver).unwrap();
    let desc = &d.description;
    assert_eq!(d.resources.svgs.len(), 1, "one document placed twice is read once");
    assert_eq!(d.resources.lotties.len(), 2);
    assert_eq!(d.fonts.len(), 3, "the session's two fonts and the document's own Roboto");
    let svg = &d.resources.svgs[0];
    assert!(svg.has_animations());
    assert_eq!(svg.animation_duration(), Some(8.0));
    assert!(!svg.warnings().iter().any(|w| format!("{w:?}").contains("NoFonts")), "the document's font crossed: {:?}", svg.warnings());
    match &desc.layers[0].elements[0].kind {
        ElementKind::Svg { view, .. } => {
            assert_eq!((view.clock, view.time_scale, view.looped, view.play), (None, 1.5, true, true));
            let dot = view.parts.iter().find(|p| p.id == "dot").expect("the dot's override");
            assert_eq!(dot.scale_x, 1.4);
            assert_eq!(view.images.len(), 1);
            assert!(view.images[0].0.starts_with("data:image/png;base64,"));
        }
        k => panic!("{k:?}"),
    }
    match &desc.layers[0].elements[1].kind {
        ElementKind::Svg { view, .. } => {
            assert_eq!((view.clock, view.clip_to_document), (Some(1.0), true));
            assert_eq!(view.source.map(|s| s.width), Some(220.0));
        }
        k => panic!("{k:?}"),
    }
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::SvgPart { element: 1, part, property: AnimatedProperty::TrimEnd, .. } if part == "line")));
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::SvgPart { part, property: AnimatedProperty::Position, .. } if part == "dot")));
    match &desc.layers[0].elements[2].kind {
        ElementKind::Lottie { options, images, .. } => {
            assert_eq!(options.range, crate::lottie::LottieRange::Marker("wave".to_string()));
            assert!(images.is_empty());
        }
        k => panic!("{k:?}"),
    }
    assert!(matches!(&desc.layers[0].elements[3].kind, ElementKind::Lottie { images, .. } if images.len() == 1 && images[0].0 == "badge"));
    match &desc.layers[1].elements[0].kind {
        ElementKind::Captions { track, layout, style, placement } => {
            assert_eq!(track.count(), 2);
            assert!(track.cues()[1].text().contains("place of its own"));
            let safe = layout.expect("the layout").safe_area();
            assert!((safe.x - 1280.0 * 0.06).abs() < 0.01);
            assert_eq!(*placement, crate::captions::CaptionPlacement::SafeAreaGuide(safe));
            assert!(style.as_ref().is_some_and(|s| s.size == 30.0 && s.outline_color.is_some()));
        }
        k => panic!("{k:?}"),
    }
}

#[test]
fn an_svg_override_of_a_part_the_document_lacks_is_refused() {
    let mut b = blob("svg-lottie-captions");
    let (_, strg) = section(&b, "STRG");
    let (_, sprt) = section(&b, "SPRT");
    let offset = u32::from_le_bytes(b[sprt..sprt + 4].try_into().unwrap()) as usize;
    b[strg + offset] = b'X';
    assert!(read(&b).unwrap_err().to_string().contains("has no part"));
}

#[test]
fn formations_reads_every_way_in_and_poses_the_travelling_elements() {
    let d = read(&blob("formations")).unwrap();
    let f = &d.description.formations;
    assert_eq!(f.len(), 1);
    let m = &f[0].members;
    assert_eq!(m.len(), 40);
    assert!(matches!(&m[0].path, ArrivalPathDescription::Straight { start, start_time: 0.0, arrival_time: 1.0, .. } if start.y == 760.0 && start.rotation == 90.0));
    assert!(matches!(&m[8].path, ArrivalPathDescription::Curved { options, .. } if options.bend == 0.5));
    assert!(matches!(&m[16].path, ArrivalPathDescription::Spiral { start_radius: 160.0, options, .. } if options.spins_with_path && options.turns == 1.25));
    match &m[24].path {
        ArrivalPathDescription::SwayingFall { parameters, air_offset: Some(air), start_time, arrival_time, .. } => {
            assert!(parameters[0] >= 185.0 && parameters[0] <= 250.0, "the sink speed the random draw gave");
            assert!(air.len() >= 64);
            assert!(start_time < arrival_time);
        }
        p => panic!("{p:?}"),
    }
    match &m[32].path {
        ArrivalPathDescription::Sampled { poses, .. } => assert_eq!(poses.len(), 64, "one second sampled at the minimum"),
        p => panic!("{p:?}"),
    }
    // the travelling squares are the second layer's elements (added in arrival order)
    let mut travel: Vec<u32> = d.description.layers[1].elements.iter().map(|e| e.id).collect();
    let mut posed: Vec<u32> = m.iter().map(|x| x.travelling[0]).collect();
    let first = posed[0];
    travel.sort_unstable();
    posed.sort_unstable();
    assert_eq!(posed, travel);
    let travel = [first];
    // posed natively: member 0 halfway (straight, cubic-out) is between its start and its target, off both
    let fonts = fonts();
    let mut drawing = Drawing::new(&d.description, &d.resources, &fonts).unwrap();
    drawing.set_time(0.5);
    let b = drawing.element_bounds(travel[0]).expect("the travelling square is shown at 0.5 s");
    assert!(b.y > 120.0 && b.y < 760.0, "{b:?}");
}

#[test]
fn iris_morphs_pieces_reads_its_iris_morphs_hairline_and_falloff_dots() {
    let d = read(&blob("iris-morphs-pieces")).unwrap();
    let desc = &d.description;
    let t = desc.layer_transition.as_ref().expect("the iris");
    assert_eq!(t.transition.kind(), crate::planes::DrawingTransitionKind::Iris);
    assert_eq!((t.transition.center().x, t.transition.center().y, t.transition.softness()), (640.0, 360.0, 60.0));
    assert_eq!(t.transition.profile(), crate::planes::DrawingWipeProfile::Smooth);
    let top = &desc.layers[2];
    match &top.elements[0].kind {
        ElementKind::Path { morph: Some(m), stroke: Some(_), fill_color: Some(_), .. } => assert_eq!((m.samples, m.fraction), (0, 0.0)),
        k => panic!("{k:?}"),
    }
    assert!(desc.bindings.iter().any(|b| matches!(b, BindingDescription::Track { target: TargetDescription::Element(5), property: AnimatedProperty::MorphFraction, .. })));
    match &top.elements[1].kind {
        ElementKind::BrushStrokes { transition: Some(m), set, .. } => {
            // every stroke of the first set in its order, then the second set's strokes left without a partner
            assert!(m.pairs.len() >= 40);
            assert!(m.pairs[..40].iter().enumerate().all(|(k, (a, _))| *a == Some(k as u32)));
            assert_eq!((m.spread, m.delays.len()), (0.5, m.pairs.len()));
            assert_eq!(*set, m.from);
        }
        k => panic!("{k:?}"),
    }
    assert!(matches!(&top.elements[2].kind, ElementKind::Path { stroke: Some(s), .. } if s.width_mode() == crate::paths::StrokeWidthMode::OutputPixels));
    let dots = &top.elements[3];
    assert!(matches!(dots.kind, ElementKind::Particles { falloff: true, .. }) && (dots.opacity - 0.6).abs() < 1e-6);
    // Built: the falloff dots under an opacity become a group (composited once), re-made at each time with their id.
    let fonts = fonts();
    let mut drawing = Drawing::new(desc, &d.resources, &fonts).unwrap();
    for time in [0.5, 1.0, 1.5] {
        drawing.set_time(time);
        let shape = drawing.element(dots.id).expect("the dots keep their id frame after frame");
        assert!(matches!(shape.kind(), crate::shapes::ShapeKind::Group(_)), "falloff + opacity = a group");
    }
}

#[test]
fn per_cluster_text_reads_its_shaping_modes_and_builds_them() {
    use crate::text::TextShapingMode;
    use crate::text::TextShapingMode::{PerCluster, WholeParagraph};
    let d = read(&blob("per-cluster-text")).unwrap();
    let text = &d.description.layers[1].elements;
    let modes: Vec<TextShapingMode> = text
        .iter()
        .map(|e| match &e.kind {
            ElementKind::Text { shaping, .. } | ElementKind::TextBlock { shaping, .. } => *shaping,
            k => panic!("{k:?}"),
        })
        .collect();
    // The two labels, then whole paragraph (two lines, a block), then per cluster (two lines, a block).
    assert_eq!(modes, [WholeParagraph, WholeParagraph, WholeParagraph, WholeParagraph, WholeParagraph, PerCluster, PerCluster, PerCluster]);
    let captions: Vec<TextShapingMode> = d.description.layers[2]
        .elements
        .iter()
        .map(|e| match &e.kind {
            ElementKind::Captions { style: Some(s), .. } => s.shaping,
            k => panic!("{k:?}"),
        })
        .collect();
    assert_eq!(captions, [WholeParagraph, PerCluster]);

    // Built: per cluster, the combining marks' widths (their ink's right edge, negative in Open Sans) pull the line in,
    // and the block is laid out per cluster.
    let fonts = fonts();
    let mut drawing = Drawing::new(&d.description, &d.resources, &fonts).unwrap();
    let mut width = |id| match drawing.element(id).map(|s| s.kind()) {
        Some(crate::shapes::ShapeKind::Text(t)) => (t.width(), t.shaping()),
        other => panic!("{other:?}"),
    };
    let (whole, whole_mode) = width(text[2].id);
    let (per, per_mode) = width(text[5].id);
    assert_eq!((whole_mode, per_mode), (WholeParagraph, PerCluster));
    assert!(per < whole - 5.0, "{per} vs {whole}");
    match drawing.element(text[7].id).map(|s| s.kind()) {
        Some(crate::shapes::ShapeKind::TextBlock(b)) => assert_eq!(b.layout().shaping(), PerCluster),
        other => panic!("{other:?}"),
    }
}

#[test]
fn angled_wipe_reads_its_angle_and_band() {
    let d = read(&blob("angled-wipe")).unwrap();
    let t = d.description.layer_transition.as_ref().unwrap();
    assert_eq!((t.transition.kind(), t.transition.angle_degrees(), t.transition.softness()), (crate::planes::DrawingTransitionKind::AngledWipe, 30.0, 40.0));
    assert_eq!(t.transition.profile(), crate::planes::DrawingWipeProfile::Linear);
}

#[test]
fn live_ownership_reads_its_live_picture_ownership_map_and_pieces() {
    let d = read(&blob("live-ownership")).unwrap();
    assert_eq!(d.slots[0].kind, RESOURCE_LIVE);
    assert_eq!((d.resources.images[0].width(), d.resources.images[0].height()), (64, 32));
    let els = &d.description.layers[0].elements;
    match &els[4].kind {
        ElementKind::Ownership { size, owners, elements, colors, options, .. } => {
            assert_eq!((*size, *elements, colors.len()), ((32, 16), 3, 3));
            assert_eq!((owners[0], owners[15], owners[31]), (0, 1, -1));
            assert_eq!(options.seam_color, Some(Color::from_rgb(0, 0, 0)));
        }
        k => panic!("{k:?}"),
    }
    for k in 0..6 {
        match &els[5 + k].kind {
            ElementKind::TextBlock { look: Some(l), .. } => assert_eq!(l.clusters, (k as i64, 1)),
            other => panic!("{other:?}"),
        }
    }
    // a live picture that is not embedded is asked of the resolver like any picture
    let mut b = blob("live-ownership");
    let (_, rsrc) = section(&b, "RSRC");
    b[rsrc + 8..rsrc + 16].copy_from_slice(&7u64.to_le_bytes());
    set_u32(&mut b, rsrc + 28, 0);
    let live = crate::images::LivePicture::new(64, 32).unwrap();
    let r = read_with(&b, &|slot| {
        assert_eq!((slot.kind, slot.handle), (RESOURCE_LIVE, 7));
        Ok(ResolvedResource::Picture(live.image_source()))
    })
    .unwrap();
    assert_eq!(r.resources.images[0], live.image_source());
}

// ---- SVG document sets (1.2)

/// A set's bytes as the managed side writes them (cbds-format.md section 7).
fn set_bytes(markup: &str, documents: &[&str], links: &[(u32, &str, u32)]) -> Vec<u8> {
    let mut b = Vec::new();
    let text = |b: &mut Vec<u8>, t: &str| {
        b.extend_from_slice(&(t.len() as u32).to_le_bytes());
        b.extend_from_slice(t.as_bytes());
    };
    text(&mut b, markup);
    b.extend_from_slice(&(documents.len() as u32).to_le_bytes());
    for d in documents {
        text(&mut b, d);
    }
    b.extend_from_slice(&(links.len() as u32).to_le_bytes());
    for (from, href, to) in links {
        b.extend_from_slice(&from.to_le_bytes());
        text(&mut b, href);
        b.extend_from_slice(&to.to_le_bytes());
    }
    b
}

#[test]
fn an_svg_document_set_reads_its_markup_documents_and_links() {
    //Arrange
    let b = set_bytes("<svg xmlns=\"http://www.w3.org/2000/svg\"/>", &["<svg id=\"one\"/>", "<svg id=\"two\"/>"], &[(0, "a.svg", 1), (1, "b.svg", 2), (2, "../page.svg", 0)]);
    //Act
    let (markup, set) = svg_resource(SVG_DOCUMENT_SET, &b).unwrap();
    //Assert
    assert_eq!(markup, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>");
    assert_eq!((set.len(), set.text(1), set.text(2)), (2, Some("<svg id=\"one\"/>"), Some("<svg id=\"two\"/>")));
    assert_eq!(set.links().collect::<Vec<_>>(), vec![(0, "a.svg", 1), (1, "b.svg", 2), (2, "../page.svg", 0)]);
    let (plain, none) = svg_resource(0, b"<svg/>").unwrap();
    assert!(plain == "<svg/>" && none.is_empty(), "flags 0: the markup alone");
}

#[test]
fn every_truncation_and_damage_of_an_svg_document_set_is_refused_without_a_panic() {
    //Arrange
    let good = set_bytes("<svg/>", &["<svg id=\"one\"/>"], &[(0, "a.svg", 1), (1, "self.svg", 1)]);
    let error = |b: &[u8]| svg_resource(SVG_DOCUMENT_SET, b).err().unwrap_or_default();
    //Act / Assert: every shorter length, a byte more, unknown flags
    for len in 0..good.len() {
        assert!(svg_resource(SVG_DOCUMENT_SET, &good[..len]).is_err(), "truncated to {len} bytes was accepted");
    }
    let mut longer = good.clone();
    longer.push(0);
    assert!(error(&longer).contains("follow the set's last link"));
    assert!(svg_resource(2, &good).unwrap_err().contains("flags 2 are not known"));
    // a link to a document the set lacks, a link from one, an empty href, an href named twice, too many documents, text
    // that is not UTF-8
    assert!(error(&set_bytes("<svg/>", &["<svg/>"], &[(0, "a.svg", 2)])).contains("link 0"));
    assert!(error(&set_bytes("<svg/>", &["<svg/>"], &[(5, "a.svg", 1)])).contains("link 0"));
    assert!(error(&set_bytes("<svg/>", &["<svg/>"], &[(0, "", 1)])).contains("href"));
    assert!(error(&set_bytes("<svg/>", &["<svg/>"], &[(0, "a.svg", 1), (0, "a.svg", 0)])).contains("already"));
    let mut many = set_bytes("<svg/>", &[], &[]);
    many[10..14].copy_from_slice(&10_000u32.to_le_bytes());
    assert!(error(&many).contains("at most 256"), "{}", error(&many));
    let mut bad = good.clone();
    bad[4] = 0xFF;
    assert!(error(&bad).contains("not UTF-8"));
    // every byte overwritten: an error or a set, never a panic
    for at in 0..good.len() {
        for v in [0x00u8, 0xFF, 0x7F, 0x80] {
            let mut c = good.clone();
            c[at] = v;
            let _ = svg_resource(SVG_DOCUMENT_SET, &c);
        }
    }
}

#[test]
fn svg_external_documents_reads_its_set_and_draws_the_separate_documents() {
    //Arrange
    let fonts = fonts();
    let b = blob("svg-external-documents");
    //Act
    let d = read_with_fonts(&b, &fonts, &no_resolver).unwrap();
    //Assert
    let slot = d.slots.iter().find(|s| s.kind == RESOURCE_SVG).unwrap();
    assert_eq!(slot.flags, SVG_DOCUMENT_SET, "the page crosses as a set");
    let svg = &d.resources.svgs[0];
    let has = |kind: crate::svg::DrawingSvgWarningKind, href: &str| svg.warnings().iter().any(|w| w.kind == kind && w.message.contains(href));
    assert!(has(crate::svg::DrawingSvgWarningKind::ImageNeedsPixels, "'parts/missing.svg'"), "{:?}", svg.warnings());
    assert!(has(crate::svg::DrawingSvgWarningKind::NestedSvgImageNotDrawn, "'../page.svg'"), "{:?}", svg.warnings());
    // and the pictures, which a parse always reports (their pixels are supplied to the drawing: LIMG): the badge's
    // embedded one, the page's tile file (an image and an feImage) and the frame's (the same file, written relative to
    // the frame) - each message with the href as written
    assert!(has(crate::svg::DrawingSvgWarningKind::ImageNeedsPixels, "embedded png picture"), "{:?}", svg.warnings());
    assert!(has(crate::svg::DrawingSvgWarningKind::ImageNeedsPixels, "'parts/tile.png'"), "{:?}", svg.warnings());
    assert!(has(crate::svg::DrawingSvgWarningKind::ImageNeedsPixels, "'tile.png'"), "{:?}", svg.warnings());
    assert_eq!(svg.warnings().len(), 5, "nothing else: {:?}", svg.warnings());
    let tree = svg.element_tree();
    for (id, renderable) in [("badge-meet", true), ("badge-stretched", true), ("frame", true), ("star", true), ("missing", false)] {
        assert_eq!(tree.nodes()[tree.find(id).unwrap()].renderable, renderable, "{id}");
    }
    Drawing::new(&d.description, &d.resources, &fonts).unwrap();
    // the pictures cross as the document's pictures: the badge's embedded checkerboard by its data: URL, the tile file
    // once, named by the page's href and by the frame's key
    let images = match &d.description.layers[0].elements[0].kind {
        ElementKind::Svg { view, .. } => view.images.clone(),
        k => panic!("{k:?}"),
    };
    let keys: Vec<&str> = images.iter().map(|(k, _)| k.as_str()).collect();
    assert!(keys[0].starts_with("data:image/png;base64,"), "{keys:?}");
    assert_eq!(keys[1..], ["parts/tile.png", "\u{1}2\u{1}tile.png"]);
    assert_eq!(images[1].1, images[2].1, "one picture, two keys");
    assert_eq!(d.resources.images.len(), 2);
    assert_eq!((d.resources.images[0].width(), d.resources.images[0].height()), (4, 4));
    assert_eq!((d.resources.images[1].width(), d.resources.images[1].height()), (8, 8));
}
