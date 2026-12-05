//! GPU proofs of the VR side of the 2D drawings: drawings made
//! from DESCRIPTIONS (plain data, what the managed side's blob is read into), rendered by
//! `Drawing::render` into a panel-sized `Rgba8UnormSrgb` texture on this machine's Vulkan adapter
//! and read back as PNGs - several times of the same drawing where it moves. Also: a drawing that
//! did not change and whose clock did not advance records nothing; the exports and services.
//! The fonts are the repository's Doto test font. See tests/support for where images go.

// Only the scenes' helpers (stroke records painted from a picture) are used here.
#[allow(dead_code)]
mod demo;
mod support;

use std::sync::Arc;

use codebrix_hmd_animation::animation::{EasingKind, PlaybackController, TrackLoopMode};
use codebrix_hmd_animation::captions::{CaptionStyle, CaptionTrack};
use codebrix_hmd_animation::effects::{DrawingEffects, DrawingFrameOperations, FrameVignette};
use codebrix_hmd_animation::fills::{ColorStop, GradientSpread, LinearGradientFill, RadialGradientFill};
use codebrix_hmd_animation::formations::FormationPose;
use codebrix_hmd_animation::images::{ImageSampling, ImageSource, SpritePlayback, SpriteSheet};
use codebrix_hmd_animation::lottie::{DrawingLottie, DrawingLottieAspect, DrawingLottieOptions, LottiePlayOptions};
use codebrix_hmd_animation::models::{AnimatedProperty, BindingMode, DrawingCamera, DrawingTransform, PathTravelOptions, StaggerOptions};
use codebrix_hmd_animation::paths::{PathGeometry, PathStrokeCap, PathStrokeJoin, PathStrokeStyle, PathStrokeStyleOptions};
use codebrix_hmd_animation::planes::{DrawingNoiseKind, DrawingParticleEmitter, DrawingParticleSystem, DrawingTransition, DrawingTransitionDirection};
use codebrix_hmd_animation::rendering::{OffscreenRenderer, RenderStats};
use codebrix_hmd_animation::safe_areas::{SafeAreaCheckOptions, SafeAreaGuides};
use codebrix_hmd_animation::shapes::{ArrowShapeOptions, BrushStrokesOptions, ImageShapeOptions, LineShapeOptions, NoiseShapeOptions, PolylineShapeOptions, RectangleShapeOptions, ShapeOptions, SpriteShapeOptions, TextShapeOptions};
use codebrix_hmd_animation::svg::{DrawingSvg, DrawingSvgAspect, DrawingSvgOptions};
use codebrix_hmd_animation::text::{TextAlign, TextLayoutOptions, TextRunDescriptor, TextShapingMode, TextUnit};
use codebrix_hmd_animation::vr::description::*;
use codebrix_hmd_animation::vr::{Drawing, DrawingEvent, FontSet};
use codebrix_hmd_animation::{Color, MaskMeaning, PointF, RectangleF};
use codebrix_hmd_gpu::wgpu;
use support::{Proof, append_cost, doto_bytes, fixture, over, proof, write_png};

const PANEL: (u32, u32) = (1024, 640);
const INK: Color = Color::from_rgb(236, 236, 244);
const DIM: Color = Color::from_rgb(140, 146, 170);
const GOLD: Color = Color::from_rgb(255, 190, 80);

fn fonts() -> FontSet {
    let mut f = FontSet::new();
    f.add(doto_bytes(), None, &[]).unwrap();
    f
}

fn el(kind: ElementKind) -> ElementDescription {
    ElementDescription::new(kind)
}

fn text(t: &str, x: f32, y: f32, size: f32, color: Color) -> ElementDescription {
    el(ElementKind::Text { text: t.into(), origin: PointF::new(x, y), size, options: TextShapeOptions { color: Some(color), ..TextShapeOptions::default() }, fill: None, shaping: TextShapingMode::WholeParagraph })
}

fn filled_rect(x: f32, y: f32, w: f32, h: f32, color: Color, corner: f32) -> ElementDescription {
    el(ElementKind::Rectangle { rect: RectangleF::new(x, y, w, h), options: RectangleShapeOptions { is_filled: true, color: Some(color), corner_radius: corner, stroke_thickness: 1.0 }, fill: None })
}

fn key(time: f64, value: [f32; 4], easing: EasingKind) -> KeyDescription {
    KeyDescription { time, value, easing: EasingDescription::Kind(easing) }
}

fn float_track(keys: &[(f64, f32, EasingKind)], loop_mode: TrackLoopMode) -> TrackDescription {
    TrackDescription { kind: TrackKind::Float, loop_mode, keys: keys.iter().map(|k| key(k.0, [k.1, 0.0, 0.0, 0.0], k.2)).collect() }
}

/// A panel description: the calibrated size, a dark background, a title.
fn panel(title: &str) -> DrawingDescription {
    let mut header = LayerDescription::new("Header", INK);
    header.elements.push(text(title, 32.0, 52.0, 30.0, INK));
    DrawingDescription { calibration_size: PANEL, background: Color::from_rgb(18, 20, 30), layers: vec![header], ..DrawingDescription::default() }
}

/// Renders the drawing at its time into the proof texture (when it needs it), reads it back
/// composited over the panel's dark backdrop, and returns the pixels and the stats.
fn shot(p: &mut Proof, renderer: &mut OffscreenRenderer, drawing: &mut Drawing, width: u32, height: u32) -> (Vec<u8>, Option<RenderStats>) {
    let view = p.target(width, height).1.clone();
    let mut encoder = p.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("drawing proof") });
    let stats = drawing.render(&p.gpu, renderer, &mut encoder, &view, width, height);
    p.gpu.queue().submit([encoder.finish()]);
    p.gpu.wait_idle().unwrap();
    p.check_errors();
    (over(&p.read(), [18, 20, 30]), stats)
}

/// Writes captures of `drawing` at `times` as `name-<k>-t<time>.png`; returns the pictures.
fn shots(p: &mut Proof, drawing: &mut Drawing, name: &str, times: &[f64]) -> Vec<Vec<u8>> {
    let mut renderer = OffscreenRenderer::new(&p.gpu, support::FORMAT);
    let mut out = Vec::new();
    for (k, &t) in times.iter().enumerate() {
        drawing.set_time(t);
        let (pixels, stats) = shot(p, &mut renderer, drawing, PANEL.0, PANEL.1);
        assert!(stats.is_some(), "a new time draws");
        write_png(&format!("{name}-{k}-t{t:.2}s.png"), PANEL.0, PANEL.1, &pixels);
        for r in drawing.take_reports() {
            eprintln!("{name} report: {r}");
        }
        out.push(pixels);
    }
    out
}

fn differs(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 8)).count()
}

fn star(cx: f32, cy: f32, r: f32) -> PathGeometry {
    let mut d = String::new();
    for i in 0..10 {
        let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        d.push_str(&format!("{}{} {} ", if i == 0 { "M" } else { "L" }, cx + rr * a.cos(), cy + rr * a.sin()));
    }
    d.push('Z');
    PathGeometry::parse(&d).unwrap()
}

fn gradient(a: PointF, b: PointF, c0: Color, c1: Color) -> codebrix_hmd_animation::fills::ShapeFill {
    LinearGradientFill::from_colors(a, b, c0, c1).unwrap().into()
}

/// Sessions, layers, transforms, basic shapes, fills, strokes, paths, text.
#[test]
fn layers_shapes_fills_strokes_paths_and_text_render_into_a_panel_texture() {
    let Some(mut p) = proof() else { return };
    let mut d = panel("SHAPES FILLS STROKES PATHS TEXT");
    let mut shapes = LayerDescription::new("Shapes", Color::from_rgb(120, 200, 255));
    shapes.elements.push(el(ElementKind::Rectangle { rect: RectangleF::new(40.0, 90.0, 280.0, 160.0), options: RectangleShapeOptions { is_filled: true, corner_radius: 24.0, ..RectangleShapeOptions::default() }, fill: Some(gradient(PointF::new(40.0, 90.0), PointF::new(320.0, 250.0), Color::from_rgb(230, 70, 170), Color::from_rgb(40, 200, 160))) }));
    shapes.elements.push(el(ElementKind::Circle { center: PointF::new(450.0, 170.0), radius: 75.0, options: ShapeOptions::default(), fill: Some(RadialGradientFill::new(PointF::new(425.0, 145.0), 90.0, &[ColorStop::new(0.0, Color::from_rgb(255, 245, 200)).unwrap(), ColorStop::new(1.0, Color::from_rgb(230, 100, 30)).unwrap()], GradientSpread::Pad).unwrap().into()) }));
    shapes.elements.push(el(ElementKind::Ellipse { center: PointF::new(660.0, 170.0), radius_x: 100.0, radius_y: 55.0, options: ShapeOptions { stroke_thickness: 6.0, color: Some(GOLD), is_filled: false }, fill: None }));
    shapes.elements.push(el(ElementKind::Line { x1: 790.0, y1: 100.0, x2: 990.0, y2: 240.0, options: LineShapeOptions { stroke_thickness: 8.0, color: Some(INK) } }));
    shapes.elements.push(el(ElementKind::Arrow { x1: 800.0, y1: 250.0, x2: 980.0, y2: 120.0, options: ArrowShapeOptions { stroke_thickness: 5.0, color: Some(Color::from_rgb(120, 230, 120)), ..ArrowShapeOptions::default() } }));
    let hexagon: Vec<PointF> = (0..6).map(|i| { let a = std::f32::consts::PI / 3.0 * i as f32; PointF::new(140.0 + 70.0 * a.cos(), 380.0 + 70.0 * a.sin()) }).collect();
    shapes.elements.push(el(ElementKind::Polyline { points: hexagon, options: PolylineShapeOptions { stroke_thickness: 4.0, color: Some(Color::from_rgb(255, 150, 90)), is_closed: true, is_filled: true }, fill: None }));
    let dashed = PathStrokeStyle::new(7.0, PathStrokeStyleOptions { cap: PathStrokeCap::Round, join: PathStrokeJoin::Round, dash_pattern: Some(vec![18.0, 12.0]), ..PathStrokeStyleOptions::default() }).unwrap();
    shapes.elements.push(el(ElementKind::Path { geometry: PathGeometry::parse("M 270 470 C 330 300 430 520 520 360 S 680 300 740 450").unwrap(), stroke: Some(dashed), stroke_color: Some(Color::from_rgb(120, 180, 255)), fill_color: None, fill: None, trim: (0.0, 1.0, 0.0), morph: None }));
    let mut turned = el(ElementKind::Path { geometry: star(0.0, 0.0, 80.0), stroke: Some(PathStrokeStyle::new(4.0, PathStrokeStyleOptions::default()).unwrap()), stroke_color: Some(INK), fill_color: None, fill: Some(gradient(PointF::new(-80.0, -80.0), PointF::new(80.0, 80.0), GOLD, Color::from_rgb(230, 60, 60))), trim: (0.0, 1.0, 0.0), morph: None });
    turned.transform = DrawingTransform::translate(880.0, 400.0).with_rotation(18.0).with_scale(1.1);
    turned.effects = Some(DrawingEffects::drop_shadow(PointF::new(8.0, 10.0), 10.0, Color::from_rgba(0, 0, 0, 170)).unwrap());
    shapes.elements.push(turned);
    let mut words = LayerDescription::new("Text", INK);
    words.elements.push(el(ElementKind::Text { text: "GRADIENT TEXT".into(), origin: PointF::new(40.0, 560.0), size: 56.0, options: TextShapeOptions::default(), fill: Some(gradient(PointF::new(40.0, 500.0), PointF::new(560.0, 570.0), Color::from_rgb(90, 200, 255), Color::from_rgb(255, 110, 200))), shaping: TextShapingMode::WholeParagraph }));
    words.elements.push(text("Doto from bytes; y down, sRGB, straight alpha in, premultiplied out", 42.0, 605.0, 16.0, DIM));
    words.transform = DrawingTransform::default();
    d.layers.push(shapes);
    d.layers.push(words);
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-shapes", &[0.0]);
    // The rounded rectangle's middle is its gradient (not the background), the panel's corner the background.
    let at = |x: u32, y: u32| { let k = ((y * PANEL.0 + x) * 4) as usize; [pictures[0][k], pictures[0][k + 1], pictures[0][k + 2]] };
    assert_ne!(at(180, 170), [18, 20, 30]);
    assert_eq!(at(3, 630), [18, 20, 30]);
}

/// Keyframe tracks, bindings, camera, timelines, playback, cues; nothing recorded
/// when nothing changed.
#[test]
fn tracks_bindings_camera_playback_and_cues_follow_the_native_clock() {
    let Some(mut p) = proof() else { return };
    let mut d = panel("TRACKS BINDINGS CAMERA PLAYBACK");
    let mut stage = LayerDescription::new("Stage", INK);
    let mut ball = el(ElementKind::Group { color: Some(GOLD), children: vec![el(ElementKind::Circle { center: PointF::new(0.0, 0.0), radius: 40.0, options: ShapeOptions { is_filled: true, color: None, stroke_thickness: 1.0 }, fill: None })] }).with_id(1);
    ball.transform = DrawingTransform::translate(120.0, 330.0);
    stage.elements.push(ball);
    stage.elements.push(filled_rect(-60.0, -30.0, 120.0, 60.0, Color::from_rgb(90, 170, 255), 12.0).with_id(2));
    stage.elements.push(el(ElementKind::Path { geometry: PathGeometry::parse("M 120 520 C 300 380 600 640 900 500").unwrap(), stroke: Some(PathStrokeStyle::new(3.0, PathStrokeStyleOptions::default()).unwrap()), stroke_color: Some(DIM), fill_color: None, fill: None, trim: (0.0, 1.0, 0.0), morph: None }).with_id(3));
    stage.elements.push(el(ElementKind::Path { geometry: PathGeometry::parse("M 120 600 L 900 600").unwrap(), stroke: Some(PathStrokeStyle::new(10.0, PathStrokeStyleOptions { cap: PathStrokeCap::Round, ..PathStrokeStyleOptions::default() }).unwrap()), stroke_color: Some(Color::from_rgb(120, 230, 140)), fill_color: None, fill: None, trim: (0.0, 1.0, 0.0), morph: None }).with_id(4));
    d.layers.push(stage);
    let mut hud = LayerDescription::new("Hud", DIM);
    hud.parallax = 0.0;
    hud.elements.push(text("the camera pans and zooms the stage; this line stays (parallax 0)", 32.0, 90.0, 16.0, DIM));
    d.layers.push(hud);
    d.curves = vec![SampledCurve::sample(|t| 1.0 - (1.0 - t).powi(3))];
    d.tracks = vec![
        // 0: the ball's position, a point track with a sampled curve, ping-pong.
        TrackDescription { kind: TrackKind::Point, loop_mode: TrackLoopMode::PingPong, keys: vec![key(0.0, [120.0, 330.0, 0.0, 0.0], EasingKind::Linear), KeyDescription { time: 2.0, value: [880.0, 230.0, 0.0, 0.0], easing: EasingDescription::Sampled(0) }] },
        // 1: the ball's colour.
        TrackDescription { kind: TrackKind::Color, loop_mode: TrackLoopMode::Hold, keys: vec![key(0.0, [255.0, 190.0, 80.0, 255.0], EasingKind::Linear), key(3.0, [230.0, 60.0, 120.0, 255.0], EasingKind::SineInOut)] },
        // 2: progress along the path (0..1 over 3 s).
        float_track(&[(0.0, 0.0, EasingKind::Linear), (3.0, 1.0, EasingKind::CubicInOut)], TrackLoopMode::Hold),
        // 3: draw-on of the green line.
        float_track(&[(0.0, 0.0, EasingKind::Linear), (2.5, 1.0, EasingKind::QuadOut)], TrackLoopMode::Hold),
        // 4: camera zoom.
        float_track(&[(0.0, 1.0, EasingKind::Linear), (3.0, 1.35, EasingKind::SineInOut)], TrackLoopMode::Hold),
        // 5: box rotation.
        float_track(&[(0.0, 0.0, EasingKind::Linear), (3.0, 360.0, EasingKind::Linear)], TrackLoopMode::Loop),
    ];
    d.bindings = vec![
        BindingDescription::Track { target: TargetDescription::Element(1), property: AnimatedProperty::Position, track: 0, mode: BindingMode::Replace },
        BindingDescription::Track { target: TargetDescription::Element(1), property: AnimatedProperty::Color, track: 1, mode: BindingMode::Replace },
        BindingDescription::AlongPath { element: 2, path: PathGeometry::parse("M 120 520 C 300 380 600 640 900 500").unwrap(), progress: 2, options: PathTravelOptions { orient_to_path: true, ..PathTravelOptions::default() } },
        BindingDescription::Track { target: TargetDescription::Element(4), property: AnimatedProperty::TrimEnd, track: 3, mode: BindingMode::Replace },
        BindingDescription::Track { target: TargetDescription::Camera, property: AnimatedProperty::Scale, track: 4, mode: BindingMode::Replace },
        BindingDescription::Track { target: TargetDescription::Element(2), property: AnimatedProperty::Rotation, track: 5, mode: BindingMode::Add },
    ];
    d.camera = Some(DrawingCamera::default());
    d.timeline = Some(TimelineDescription { duration: 3.0, frames_per_second: 30.0, cues: vec![CueDescription { name: "arrive".into(), start: 1.0, end: 2.0, easing: EasingDescription::Kind(EasingKind::Linear) }] });
    d.debug_overlay = Some(DebugOverlayDescription { family_name: None, corner: codebrix_hmd_animation::rendering::DebugOverlayCorner::BottomRight, show_timecode: true, show_frame_number: true, show_cues: true, text_size: 18.0, text_color: INK, plate_color: Color::from_rgba(0, 0, 0, 150) });
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-tracks", &[0.0, 1.0, 2.0, 3.0]);
    assert!(differs(&pictures[0], &pictures[1]) > 1000 && differs(&pictures[1], &pictures[2]) > 1000);
    // The native clock: a playback controller advanced by the scene steps; cues reported.
    let mut renderer = OffscreenRenderer::new(&p.gpu, support::FORMAT);
    let mut playback = PlaybackController::with_duration(3.0, 30.0).unwrap();
    playback.play();
    drawing.set_playback(Some(playback));
    let (mut drawn, mut skipped, mut events) = (0, 0, Vec::new());
    for frame in 0..120 {
        // 90 frames a second; the drawing is paused from frame 60 to 90.
        if frame == 60 {
            drawing.playback_mut().unwrap().pause();
        }
        if frame == 90 {
            drawing.playback_mut().unwrap().play();
        }
        drawing.advance(1.0 / 90.0);
        let (_, stats) = shot(&mut p, &mut renderer, &mut drawing, 512, 320);
        if stats.is_some() { drawn += 1 } else { skipped += 1 }
        events.extend(drawing.take_events());
    }
    eprintln!("playback: {drawn} frames drawn, {skipped} not (paused), events {events:?}");
    // Paused before frame 60 advanced: frames 60 to 89 show the time frame 59 drew.
    assert_eq!(skipped, 30, "a paused drawing records nothing");
    assert!(events.contains(&DrawingEvent::CueEntered("arrive".into())));
    // Same time, same size: nothing recorded; a new size draws.
    assert!(!drawing.needs_render(512, 320));
    assert!(drawing.needs_render(1024, 640));
}

/// Images, sprites, effects, masks, frame operations, transitions, noise, particles.
#[test]
fn pictures_sprites_effects_masks_transitions_noise_and_particles() {
    let Some(mut p) = proof() else { return };
    let mut d = panel("PICTURES SPRITES EFFECTS NOISE PARTICLES");
    let picture = {
        let (w, h) = (128u32, 96u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); [(x * 2) as u8, (y * 2 + 40) as u8, 200 - (x as u8 / 2), 255] }).collect();
        ImageSource::from_rgba(&rgba, w, h).unwrap()
    };
    let sheet = {
        let (w, h) = (64u32 * 4, 64u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); let cell = x / 64; let (cx, cy) = ((x % 64) as f32 - 32.0, y as f32 - 32.0); let r = 10.0 + cell as f32 * 6.0; if cx * cx + cy * cy < r * r { [255, 120 + cell as u8 * 40, 60, 255] } else { [0, 0, 0, 0] } }).collect();
        SpriteSheet::from_grid(&ImageSource::from_rgba(&rgba, w, h).unwrap(), 4, 1, 4).unwrap()
    };
    let resources = DrawingResources { images: vec![picture], sprite_sheets: vec![sheet], ..DrawingResources::default() };
    let mut a = LayerDescription::new("A", INK);
    let mut img = el(ElementKind::Image { image: 0, destination: RectangleF::new(40.0, 90.0, 256.0, 192.0), options: ImageShapeOptions::default() });
    img.effects = Some(DrawingEffects::drop_shadow(PointF::new(10.0, 10.0), 12.0, Color::from_rgba(0, 0, 0, 200)).unwrap());
    a.elements.push(img);
    a.elements.push(el(ElementKind::Sprite { sheet: 0, destination: RectangleF::new(330.0, 120.0, 128.0, 128.0), options: SpriteShapeOptions { frames_per_second: 6.0, playback: SpritePlayback::Loop, sampling: ImageSampling::Linear, ..SpriteShapeOptions::default() } }));
    let mut glowing = el(ElementKind::Path { geometry: star(560.0, 190.0, 70.0), stroke: None, stroke_color: None, fill_color: Some(GOLD), fill: None, trim: (0.0, 1.0, 0.0), morph: None });
    glowing.effects = Some(DrawingEffects::glow(18.0, Color::from_rgb(255, 160, 40), 1.4).unwrap());
    a.elements.push(glowing);
    a.elements.push(el(ElementKind::Noise { rect: RectangleF::new(680.0, 100.0, 300.0, 180.0), kind: DrawingNoiseKind::Caustics, seed: 7, frequency: 0.03, options: NoiseShapeOptions::default() }));
    let mut fountain = DrawingParticleSystem::new(1);
    {
        let e = fountain.add_emitter(DrawingParticleEmitter::new());
        e.set_x(170.0);
        e.set_y(600.0);
        e.set_rate(90.0).unwrap();
        e.set_lifetime(2.0).unwrap();
        e.set_direction(-90.0);
        e.set_spread(24.0);
        e.set_speed(300.0);
        e.set_gravity_y(240.0);
        e.set_start_size(10.0);
        e.set_end_size(3.0);
        e.set_start_color(Color::from_rgb(140, 220, 255));
        e.set_end_color(Color::from_rgb(40, 90, 255));
    }
    a.elements.push(el(ElementKind::Particles { system: fountain, softness: Some(1.0), falloff: false }));
    let mut masked = LayerDescription::new("Masked", INK);
    masked.elements.push(el(ElementKind::Rectangle { rect: RectangleF::new(330.0, 330.0, 300.0, 280.0), options: RectangleShapeOptions { is_filled: true, ..RectangleShapeOptions::default() }, fill: Some(gradient(PointF::new(330.0, 330.0), PointF::new(630.0, 610.0), Color::from_rgb(255, 80, 120), Color::from_rgb(80, 120, 255))) }));
    masked.mask = Some(MaskDescription::Inside(star(480.0, 470.0, 140.0)));
    masked.frame_operations = Some(DrawingFrameOperations::default().with_vignette(FrameVignette { center_x: 0.5, center_y: 0.5, radius_x: 0.6, radius_y: 0.6, strength: 0.8, minimum: 0.2 }).unwrap());
    // Two layers crossing over by a wipe whose progress follows a track.
    let mut one = LayerDescription::new("One", INK);
    one.elements.push(filled_rect(680.0, 330.0, 300.0, 270.0, Color::from_rgb(40, 140, 220), 18.0));
    one.elements.push(text("ONE", 780.0, 480.0, 48.0, INK));
    let mut two = LayerDescription::new("Two", INK);
    two.elements.push(filled_rect(680.0, 330.0, 300.0, 270.0, Color::from_rgb(220, 120, 40), 18.0));
    two.elements.push(text("TWO", 780.0, 480.0, 48.0, INK));
    d.layers.extend([a, masked, one, two]);
    d.tracks = vec![float_track(&[(0.0, 0.0, EasingKind::Linear), (2.0, 1.0, EasingKind::SineInOut)], TrackLoopMode::Hold)];
    d.layer_transition = Some(LayerTransitionDescription { outgoing: "One".into(), incoming: "Two".into(), transition: DrawingTransition::wipe(DrawingTransitionDirection::Right, Some(40.0)).unwrap(), progress: FractionDescription::Track(0) });
    let mut drawing = Drawing::new(&d, &resources, &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-pictures", &[0.4, 1.0, 1.6]);
    assert!(differs(&pictures[0], &pictures[2]) > 1000, "particles, sprite frame and the wipe move");
}

/// Text blocks, captions, formations, path trains, staggers.
#[test]
fn text_blocks_captions_formations_trains_and_staggers() {
    let Some(mut p) = proof() else { return };
    let mut d = panel("TEXT BLOCKS CAPTIONS FORMATIONS TRAINS");
    let mut copy = LayerDescription::new("Copy", INK);
    let run = |t: &str, size: f32, c: Color| TextRunDescriptor::new(t, size, None).unwrap().with_color(c);
    copy.elements.push(el(ElementKind::TextBlock { runs: vec![run("A text block ", 26.0, INK), run("wraps, aligns and keeps its runs' colours ", 26.0, GOLD), run("as the engine that measures lays it out.", 26.0, INK)], layout: TextLayoutOptions { max_width: Some(420.0), align: TextAlign::Left, ..TextLayoutOptions::default() }, origin: PointF::new(40.0, 120.0), color: None, look: None, shaping: TextShapingMode::WholeParagraph }).with_id(10));
    copy.elements.push(el(ElementKind::TextBlock { runs: vec![run("ROLLING ALONG", 40.0, Color::from_rgb(120, 200, 255))], layout: TextLayoutOptions::default(), origin: PointF::new(560.0, 140.0), color: None, look: None, shaping: TextShapingMode::WholeParagraph }).with_id(11));
    for i in 0..6u32 {
        copy.elements.push(filled_rect(560.0 + i as f32 * 70.0, 220.0, 50.0, 50.0, Color::from_rgb(90 + i as u8 * 25, 160, 255 - i as u8 * 25), 8.0).with_id(20 + i));
    }
    for i in 0..5u32 {
        copy.elements.push(el(ElementKind::Circle { center: PointF::new(0.0, 0.0), radius: 14.0, options: ShapeOptions { is_filled: true, color: Some(GOLD), stroke_thickness: 1.0 }, fill: None }).with_id(30 + i));
    }
    let mut captions = LayerDescription::new("Captions", INK);
    captions.elements.push(el(ElementKind::Captions { track: CaptionTrack::parse_srt(&String::from_utf8(fixture("caption-scene.srt")).unwrap()).unwrap(), layout: None, style: Some(CaptionStyle::default()), placement: Default::default() }));
    let mut resting = LayerDescription::new("Resting", INK);
    let mut travelling = LayerDescription::new("Travelling", INK);
    let travelled = LayerDescription::new("Pieces", INK);
    // A formation: 40 dots arriving one after another along curved paths into a ring (the elements in their layers,
    // as the managed side's BindFormation puts them; the paths sampled as an application's path crosses).
    let mut members = Vec::new();
    for k in 0..40u32 {
        let a = std::f32::consts::TAU * k as f32 / 40.0;
        let target = PointF::new(240.0 + 110.0 * a.cos(), 470.0 + 110.0 * a.sin());
        let start = PointF::new(-40.0 + (k % 5) as f32 * 10.0, 640.0);
        let poses: Vec<FormationPose> = (0..64).map(|i| { let u = i as f32 / 63.0; let bend = (u * std::f32::consts::PI).sin() * 160.0; FormationPose::at(start.x + (target.x - start.x) * u, start.y + (target.y - start.y) * u - bend) }).collect();
        let dot = |x: f32, y: f32, c: Color| el(ElementKind::Circle { center: PointF::new(x, y), radius: 7.0, options: ShapeOptions { is_filled: true, color: Some(c), stroke_thickness: 1.0 }, fill: None });
        let (start_time, arrival_time) = (0.05 * k as f64, 0.05 * k as f64 + 1.0);
        let mut rest = dot(target.x, target.y, Color::from_rgb(255, 120, 160)).with_id(100 + k);
        rest.time_window = (Some(arrival_time), None);
        resting.elements.push(rest);
        let mut moving = dot(0.0, 0.0, Color::from_rgb(255, 220, 120)).with_id(200 + k);
        moving.time_window = (Some(start_time), Some(arrival_time));
        travelling.elements.push(moving);
        members.push(FormationMemberDescription { path: ArrivalPathDescription::Sampled { start_time, arrival_time, poses }, travelling: vec![200 + k] });
    }
    d.layers.extend([copy, captions, resting, travelling, travelled]);
    d.formations = vec![FormationDescription { members }];
    let wave = PathGeometry::parse("M 520 560 C 640 420 760 640 1000 480").unwrap();
    d.tracks = vec![float_track(&[(0.0, 0.0, EasingKind::Linear), (3.0, 1.0, EasingKind::SineInOut)], TrackLoopMode::Hold)];
    d.bindings = vec![
        BindingDescription::Stagger { elements: (20..26).collect(), options: Some(StaggerOptions { start_time: 0.2, interval: 0.2, duration: 0.6, easing: EasingKind::BackOut, from_opacity: 0.0, from_offset: PointF::new(0.0, 60.0), ..StaggerOptions::default() }) },
        BindingDescription::Train { elements: (30..35).collect(), path: wave.clone(), progress: 0, options: TrainOptionsDescription { spacing: 40.0, ..TrainOptionsDescription::default() } },
        BindingDescription::TextAlongPath { text_block: 11, unit: TextUnit::Character, layer: "Pieces".into(), path: PathGeometry::parse("M 560 400 C 700 300 860 420 1000 330").unwrap(), progress: 0, options: TrainOptionsDescription { stagger: 0.05, settle_in_place: true, ..TrainOptionsDescription::default() } },
    ];
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-text-formations", &[0.5, 1.5, 3.2]);
    assert!(differs(&pictures[0], &pictures[2]) > 1000);
}

/// SVG and Lottie documents (the browser sample's own files).
#[test]
fn svg_and_lottie_documents_play_on_the_drawings_clock() {
    let Some(mut p) = proof() else { return };
    let font = Arc::new(doto_bytes());
    let svg = |name: &str| Arc::new(DrawingSvg::from_svg(&String::from_utf8(fixture(name)).unwrap(), &DrawingSvgOptions { fonts: vec![font.clone()], ..DrawingSvgOptions::default() }).unwrap());
    let lottie = |name: &str| Arc::new(DrawingLottie::from_json(&String::from_utf8(fixture(name)).unwrap(), &DrawingLottieOptions::default()).unwrap());
    let resources = DrawingResources { svgs: vec![svg("smil-scene.svg"), svg("clock.svg")], lotties: vec![lottie("C_busy_scene.json"), lottie("D_features.json")], ..DrawingResources::default() };
    let mut d = panel("SVG AND LOTTIE");
    let mut docs = LayerDescription::new("Documents", INK);
    docs.elements.push(el(ElementKind::Svg { document: 0, destination: RectangleF::new(20.0, 80.0, 480.0, 270.0), aspect: DrawingSvgAspect::Meet, view: Default::default() }));
    docs.elements.push(el(ElementKind::Svg { document: 1, destination: RectangleF::new(560.0, 80.0, 260.0, 260.0), aspect: DrawingSvgAspect::Meet, view: Default::default() }));
    docs.elements.push(el(ElementKind::Lottie { document: 0, destination: RectangleF::new(20.0, 360.0, 480.0, 270.0), aspect: DrawingLottieAspect::Meet, options: LottiePlayOptions::default(), images: Vec::new() }));
    docs.elements.push(el(ElementKind::Lottie { document: 1, destination: RectangleF::new(560.0, 360.0, 400.0, 270.0), aspect: DrawingLottieAspect::Meet, options: LottiePlayOptions::default(), images: Vec::new() }));
    d.layers.push(docs);
    let mut drawing = Drawing::new(&d, &resources, &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-svg-lottie", &[0.5, 1.7, 3.1]);
    assert!(differs(&pictures[0], &pictures[1]) > 1000);
}

/// Brush strokes, ownership maps, 2D water, safe areas, exports and services.
#[test]
fn brush_strokes_water_safe_areas_and_exports() {
    let Some(mut p) = proof() else { return };
    let records: Arc<[codebrix_hmd_animation::strokes::BrushStrokeRecord]> = demo::stroke_sets::records(6000).into();
    let resources = DrawingResources { stroke_sets: vec![StrokeSetResource { records, own_weights: None }], ..DrawingResources::default() };
    let mut d = panel("BRUSH STROKES WATER SAFE AREAS");
    let mut paint = LayerDescription::new("Paint", INK);
    let mut strokes = el(ElementKind::BrushStrokes { set: 0, options: BrushStrokesOptions::default(), tips: None, anchors: Vec::new(), pickup: None, transition: None });
    strokes.transform = DrawingTransform::translate(-20.0, 40.0).with_scale(0.62);
    paint.elements.push(strokes);
    let mut pool = LayerDescription::new("Pool", INK);
    for i in 0..8 {
        for j in 0..5 {
            pool.elements.push(filled_rect(600.0 + i as f32 * 48.0, 330.0 + j as f32 * 48.0, 44.0, 44.0, Color::from_rgb(60 + (i * 9) as u8, 150, 220), 6.0));
        }
    }
    let field = codebrix_hmd_animation::water::RippleField::new(RectangleF::new(600.0, 330.0, 384.0, 240.0), codebrix_hmd_animation::water::RippleOptions::default()).unwrap()
        .with_drops(vec![codebrix_hmd_animation::water::RippleDrop::new(PointF::new(790.0, 450.0), 1.0), codebrix_hmd_animation::water::RippleDrop::new(PointF::new(680.0, 380.0), 6.0)]).unwrap();
    pool.refraction = Some(codebrix_hmd_animation::water::WaterRefraction::new(codebrix_hmd_animation::water::WaterSource::Ripples(field)));
    let mut label = LayerDescription::new("Label", INK);
    label.elements.push(text("SAFE?", 960.0, 620.0, 40.0, GOLD).with_id(40));
    d.layers.extend([paint, pool, label]);
    d.safe_area_overlay = None;
    let mut drawing = Drawing::new(&d, &resources, &fonts()).unwrap();
    let pictures = shots(&mut p, &mut drawing, "drawing-strokes-water", &[2.0, 9.0, 18.0]);
    assert!(differs(&pictures[0], &pictures[2]) > 1000, "the strokes paint on");
    // Services and exports.
    let guide = SafeAreaGuides::broadcast_title_safe();
    let findings = drawing.check_safe_area(&guide, None, SafeAreaCheckOptions::default());
    eprintln!("safe area: {findings:?}");
    assert!(!findings.is_empty(), "the label at the corner is outside the title-safe area");
    let mask = drawing.export_mask(&p.gpu, (256, 160), MaskMeaning::Coverage).unwrap();
    let hard = drawing.export_mask(&p.gpu, (256, 160), MaskMeaning::HardEdged).unwrap();
    assert_eq!((mask.len(), hard.len()), (256 * 160, 256 * 160));
    let covered = |m: &[f32]| m.iter().filter(|v| **v > 0.5).count();
    eprintln!("masks: coverage {} pixels over half, hard-edged {}", covered(&mask), covered(&hard));
    assert!(covered(&mask) > 1000 && covered(&hard) > 1000);
    let pixels = drawing.export_pixels(&p.gpu, 512, 320).unwrap();
    write_png("drawing-export-pixels.png", 512, 320, &pixels);
    let map = drawing.export_ownership_map((256, 160)).unwrap();
    eprintln!("ownership map: {} x {}", map.width(), map.height());
    let bounds = drawing.element_bounds(40).unwrap();
    assert!(bounds.x > 900.0, "{bounds:?}");
}

/// THE COSTS: GPU time of one redraw of representative drawings at 1024 x 1024 and 2048 x 2048
/// (`CODEBRIX_HMD_DEMO_COSTS=1`; appended to costs.tsv).
#[test]
fn the_cost_of_redrawing_representative_drawings() {
    if std::env::var("CODEBRIX_HMD_DEMO_COSTS").map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: set CODEBRIX_HMD_DEMO_COSTS=1 to measure");
        return;
    }
    let Some(mut p) = proof() else { return };
    // A text panel through the retained drawing: a title, a paragraph, a few labels.
    let mut d = panel("STATUS  14:32  SCORE 113");
    let mut body = LayerDescription::new("Body", INK);
    body.elements.push(filled_rect(24.0, 80.0, 976.0, 536.0, Color::from_rgba(40, 44, 60, 230), 20.0));
    body.elements.push(el(ElementKind::TextBlock { runs: vec![TextRunDescriptor::new("A panel of text as an application shows it in the headset: a title, a paragraph that wraps inside the panel, and a few labels. Drawn once per frame only when it changes; otherwise it costs nothing.", 30.0, None).unwrap().with_color(INK)], layout: TextLayoutOptions { max_width: Some(920.0), ..TextLayoutOptions::default() }, origin: PointF::new(52.0, 140.0), color: None, look: None, shaping: TextShapingMode::WholeParagraph }));
    for i in 0..6 {
        body.elements.push(text(&format!("LABEL {i}  VALUE {}", 100 + i * 7), 52.0, 420.0 + i as f32 * 30.0, 22.0, DIM));
    }
    d.layers.push(body);
    let empty = DrawingDescription { calibration_size: PANEL, background: Color::from_rgb(18, 20, 30), ..DrawingDescription::default() };
    let mut baseline = Drawing::new(&empty, &DrawingResources::default(), &fonts()).unwrap();
    let mut drawing = Drawing::new(&d, &DrawingResources::default(), &fonts()).unwrap();
    // Warm-up: about a second of back-to-back 2048 x 2048 renders, so that this laptop's
    // integrated GPU is at its working clock before anything is timed (the first numbers of a
    // cold GPU were up to twice as high).
    {
        let mut renderer = OffscreenRenderer::new(&p.gpu, support::FORMAT);
        let view = p.target(2048, 2048).1.clone();
        for _ in 0..150 {
            baseline.invalidate();
            let mut encoder = p.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            baseline.render(&p.gpu, &mut renderer, &mut encoder, &view, 2048, 2048);
            p.gpu.queue().submit([encoder.finish()]);
            let _ = p.gpu.device().poll(wgpu::PollType::Poll);
        }
        p.gpu.wait_idle().unwrap();
    }
    for (what, drawing) in [("empty drawing (background only: the renderer's fixed cost)", &mut baseline), ("text panel (Drawing: title, paragraph, 6 labels)", &mut drawing)] {
    for (w, h) in [(1024u32, 1024u32), (2048, 2048)] {
        let mut renderer = OffscreenRenderer::new(&p.gpu, support::FORMAT);
        let view = p.target(w, h).1.clone();
        let render = |p: &mut Proof, renderer: &mut OffscreenRenderer, drawing: &mut Drawing| {
            drawing.invalidate();
            let mut encoder = p.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            drawing.render(&p.gpu, renderer, &mut encoder, &view, w, h);
            p.gpu.queue().submit([encoder.finish()]);
            renderer.encoder_submitted();
        };
        for _ in 0..2 {
            render(&mut p, &mut renderer, drawing);
            p.gpu.wait_idle().unwrap();
        }
        // Frames back to back, as a session renders them (see support::Proof::time).
        renderer.set_gpu_timing(true);
        let (mut samples, mut last) = (Vec::new(), None);
        for _ in 0..60 {
            render(&mut p, &mut renderer, drawing);
            let _ = p.gpu.device().poll(wgpu::PollType::Poll);
            support::take_new(&mut renderer, &mut last, &mut samples);
        }
        p.gpu.wait_idle().unwrap();
        support::take_new(&mut renderer, &mut last, &mut samples);
        append_cost(what, w, h, support::median(samples), "Drawing::render, back to back, median");
    }
    }
    // The browser sample's scenes, recorded at a time in their animation.
    let (fonts, font_bytes, _) = support::demo_fonts();
    for f in &font_bytes {
        demo::svg_files::set_svg_font(f.clone());
    }
    demo::svg_files::keep_document("smil-scene", String::from_utf8(fixture("smil-scene.svg")).unwrap());
    demo::svg_files::keep_document("css-scene", String::from_utf8(fixture("css-scene.svg")).unwrap());
    demo::svg_files::keep_document("features", String::from_utf8(fixture("features.svg")).unwrap());
    for name in ["A_many_shapes.json", "B_painterly.json", "C_busy_scene.json"] {
        demo::lottie_files::set_backend_lottie(name, &fixture(name)).unwrap();
    }
    for (scene_name, what, t) in [("particles", "busy animated scene (3 particle systems, ~600 dots)", 4.0), ("formation-spiral", "busy animated scene (1213 dots spiralling into a word)", 4.0), ("svg-smil", "SVG (SMIL-animated document)", 3.0), ("svg-features", "SVG (clips, masks, gradients, blur, text)", 3.0), ("lottie-files", "Lottie (three files: 600 + 53 + 512 draws per frame)", 2.0), ("stroke-sets", "brush strokes (a GPU stroke set painting on)", 12.0), ("painting-timeline", "brush strokes (painting timeline, about 6000 strokes started)", 34.0)] {
        let index = demo::REGISTRATIONS.iter().position(|(n, _)| *n == scene_name).unwrap();
        let mut scene = (demo::REGISTRATIONS[index].1)(&fonts);
        scene.apply_settings(&demo::Settings::from_controls(scene.controls()));
        for (w, h) in [(1024u32, 1024u32), (2048, 2048)] {
            let mut frame = codebrix_hmd_animation::rendering::VectorScene::new();
            scene.render(t, &mut frame, w, h);
            let ms = p.time(&frame, w, h, 30);
            append_cost(&format!("{what} [demo '{scene_name}' at {t} s]"), w, h, ms, "OffscreenRenderer::render of the recorded scene, back to back, median");
        }
    }
}
