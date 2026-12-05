//! 2D drawings on panels in a headless session WITH a GPU (every test that needs one prints
//! SKIPPED and passes without it), and the synchronous 2D services: a committed CBDS fixture drawn
//! into a panel's texture only when it changed, both eyes seeing it; a playback clock advancing,
//! pausing and reporting its cues; a wipe; a destroyed drawing blanking its panel; text layout,
//! geometry and renders answered on the calling thread.
//!
//! The fixtures are the repository's CBDS fixtures (tests/assets/cbds, written by the managed
//! side's writer with their resources embedded) and its test fonts (Roboto, Open Sans).

use std::path::PathBuf;

use codebrix_hmd_animation::SessionWipe;
use codebrix_hmd_animation::WipeEdge;
use codebrix_hmd_runtime::codebrix_hmd_core::Pose;
use codebrix_hmd_runtime::offscreen::ScriptedFrame;
use codebrix_hmd_runtime::{PanelPlacement, codebrix_hmd_core::glam::Vec2};
use codebrix_hmd_session::drawing_services::{self as services, RenderRequest, Writer, magic, text_op};
use codebrix_hmd_session::drawings::{AttachSpec, ClockChange, clock_bits, default_look};
use codebrix_hmd_session::{EventKind, Handle, HeadlessOptics, HeadlessOptions, Session};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets")
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(assets().join("cbds").join(format!("{name}.cbds"))).expect("a CBDS fixture")
}

/// The test fonts as drawing fonts (Roboto, Open Sans).
fn fonts() -> Vec<Handle> {
    let roboto = std::fs::read(assets().join("fonts/Roboto/Roboto-Regular.ttf")).expect("Roboto");
    let open_sans = std::fs::read(assets().join("fonts/OpenSans/OpenSans-Regular.ttf")).expect("Open Sans");
    vec![services::font_create(roboto, "Roboto", Vec::new()).unwrap(), services::font_create(open_sans, "Open Sans", Vec::new()).unwrap()]
}

fn gpu_session() -> Option<Session> {
    let options = HeadlessOptions { gpu: true, optics: HeadlessOptics::Synthetic, eye_size: Some((640, 640)), ..HeadlessOptions::default() };
    match Session::open_headless(options, None) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            None
        }
    }
}

fn step(s: &Session) {
    s.step(&ScriptedFrame::head(Pose::IDENTITY)).expect("a step");
}

fn attach(s: &Session, panel: Handle, drawing: Handle, width: u32, height: u32) {
    s.panel_drawing_attach(panel, Some(AttachSpec { drawing, wipe: None, width, height, look: default_look(), second_look: default_look(), refraction_blob: None, refraction_layers: [0, 0], stereo: None })).unwrap();
}

/// Writes an eye image to the proof folder ($CODEBRIX_HMD_CAPTURES/drawings-session, else the
/// system's temporary folder) for a person to look at.
fn save(name: &str, width: u32, height: u32, rgba: &[u8]) {
    let dir = match std::env::var("CODEBRIX_HMD_CAPTURES") {
        Ok(d) if !d.is_empty() => PathBuf::from(d).join("drawings-session"),
        _ => std::env::temp_dir().join("codebrix-hmd-drawings-session"),
    };
    std::fs::create_dir_all(&dir).expect("the proof folder");
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    std::fs::write(dir.join(format!("{name}.png")), codebrix_hmd_runtime::png::encode_rgb(width, height, &rgb)).expect("a proof image");
}

/// How many pixels of an eye image are not the clear colour of the empty session's frame.
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 8)).count()
}

#[test]
fn a_drawing_on_a_panel_is_drawn_once_and_then_costs_nothing_while_it_does_not_change() {
    let Some(s) = gpu_session() else { return };
    let fonts = fonts();
    let panel = s.panel_create(PanelPlacement::head(1.2, 0.0, Vec2::new(0.8, 0.6))).unwrap();
    step(&s);
    let (_, _, empty_left) = s.capture_eyes(0).unwrap();
    // One batch: the drawing, its description and the attachment come in the same frame.
    s.batch_begin().unwrap();
    let d = s.drawing_create().unwrap();
    s.drawing_scene_set(d, &fixture("basic-shapes"), &fonts).unwrap();
    attach(&s, panel, d, 512, 384);
    s.batch_commit().unwrap();
    step(&s);
    let first = s.statistics().drawings;
    assert_eq!(first.drawings, 1);
    assert_eq!(first.attached, 1);
    assert_eq!(first.rendered, 1, "drawn in the frame it was attached in");
    assert_eq!(first.texture_bytes, 512 * 384 * 4);
    for _ in 0..3 {
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 0, "an unchanged drawing is not drawn again");
    }
    let (w, h, left) = s.capture_eyes(0).unwrap();
    let (_, _, right) = s.capture_eyes(1).unwrap();
    save("basic-shapes-left", w, h, &left);
    save("basic-shapes-right", w, h, &right);
    assert!(w == h && w > 100, "square eyes ({w} x {h})");
    let in_left = changed(&left, &empty_left);
    let in_right = changed(&right, &empty_left);
    assert!(in_left > 5000 && in_right > 5000, "both eyes show the drawing ({in_left}, {in_right} pixels changed)");
    // A commit draws again once.
    s.drawing_scene_set(d, &fixture("basic-shapes"), &fonts).unwrap();
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 1);
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 0);
    // A hidden panel is not drawn into.
    s.command(codebrix_hmd_session::Command::PanelVisible { handle: panel, visible: false }).unwrap();
    s.drawing_clock_set(d, ClockChange { mask: clock_bits::FIXED, time: 1.0, playing: false, speed: 1.0, looping: false, max_step: 0.1, duration: 0.0, frames_per_second: 0.0 }).unwrap();
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 0, "nothing is drawn for a hidden panel");
    s.command(codebrix_hmd_session::Command::PanelVisible { handle: panel, visible: true }).unwrap();
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 1, "shown again: drawn at its new time");
    // Destroying the drawing blanks the panel.
    s.destroy(d).unwrap();
    step(&s);
    let (_, _, after) = s.capture_eyes(0).unwrap();
    assert!(changed(&after, &empty_left) < 50, "the panel shows nothing once its drawing is gone");
    assert_eq!(s.statistics().drawings.drawings, 0);
}

#[test]
fn a_playback_clock_advances_natively_redraws_each_frame_pauses_and_reports_its_cues() {
    let Some(s) = gpu_session() else { return };
    let fonts = fonts();
    let panel = s.panel_create(PanelPlacement::head(1.2, 0.0, Vec2::new(0.8, 0.45))).unwrap();
    let d = s.drawing_create().unwrap();
    s.drawing_scene_set(d, &fixture("tracks-camera-timeline"), &fonts).unwrap();
    attach(&s, panel, d, 640, 360);
    let play = ClockChange { mask: clock_bits::PLAYBACK | clock_bits::LOOPING | clock_bits::SEEK | clock_bits::PLAYING, time: 0.0, playing: true, speed: 1.0, looping: false, max_step: 0.1, duration: 3.0, frames_per_second: 30.0 };
    s.drawing_clock_set(d, play).unwrap();
    let mut cues = Vec::new();
    let mut rendered = 0;
    for _ in 0..300 {
        step(&s);
        rendered += s.statistics().drawings.rendered;
        for e in s.poll_events(256) {
            if e.kind == EventKind::DrawingCue {
                assert_eq!(e.handle, d.0);
                cues.push((e.i0, e.text.clone()));
            }
        }
    }
    let clock = s.drawing_clock(d).unwrap().expect("published");
    assert!(clock.playback && !clock.playing && clock.at_end, "the playback ran to its end and stopped: {clock:?}");
    assert!((clock.time - 3.0).abs() < 1e-9);
    assert!(rendered >= 260 && rendered <= 275, "redrawn in every frame while playing (3 s at 90 Hz), then not: {rendered}");
    assert!(cues.iter().any(|(k, _)| *k == 0) && cues.iter().any(|(k, _)| *k == 1), "cues entered and left: {cues:?}");
    assert_eq!(cues.iter().filter(|(k, _)| *k == 2).count(), 1, "the end is reported once: {cues:?}");
    // Paused: nothing more is drawn; a seek draws once.
    s.drawing_clock_set(d, ClockChange { mask: clock_bits::SEEK, time: 1.0, ..play }).unwrap();
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 1);
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 0);
    assert!((s.drawing_clock(d).unwrap().unwrap().time - 1.0).abs() < 1e-9);
}

#[test]
fn a_wipe_between_two_drawings_is_drawn_and_changes_with_its_progress() {
    let Some(s) = gpu_session() else { return };
    let fonts = fonts();
    let panel = s.panel_create(PanelPlacement::head(1.2, 0.0, Vec2::new(0.8, 0.6))).unwrap();
    let a = s.drawing_create().unwrap();
    let b = s.drawing_create().unwrap();
    s.drawing_scene_set(a, &fixture("basic-shapes"), &fonts).unwrap();
    s.drawing_scene_set(b, &fixture("pictures-effects-transition"), &fonts).unwrap();
    // (A headless step applies every batch queued before it, whatever the time it takes, so the
    // first step makes both drawings; the further steps only add frames.)
    for _ in 0..3 {
        step(&s);
    }
    let mut images = Vec::new();
    for progress in [0.0f32, 0.5, 1.0] {
        let wipe = SessionWipe::new(progress, WipeEdge::Line { angle_degrees: 0.0 }, 0.0);
        s.panel_drawing_attach(panel, Some(AttachSpec { drawing: a, wipe: Some((b, wipe)), width: 512, height: 384, look: default_look(), second_look: default_look(), refraction_blob: None, refraction_layers: [0, 0], stereo: None })).unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 1, "a new wipe progress draws once");
        let (w, h, image) = s.capture_eyes(0).unwrap();
        save(&format!("wipe-{progress}"), w, h, &image);
        images.push(image);
    }
    let (a01, a12) = (changed(&images[0], &images[1]), changed(&images[1], &images[2]));
    assert!(a01 > 300 && a12 > 300, "the wipe moves ({a01}, {a12} pixels changed)");
    assert!(s.panel_drawing_attach(panel, Some(AttachSpec { drawing: a, wipe: Some((a, SessionWipe::new(0.5, WipeEdge::Line { angle_degrees: 0.0 }, 0.0))), width: 64, height: 64, look: default_look(), second_look: default_look(), refraction_blob: None, refraction_layers: [0, 0], stereo: None })).is_err());
}

fn text_request(op: u16, fonts: &[Handle], body: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(magic::TEXT);
    w.u16(magic::VERSION);
    w.u16(op);
    w.u32(fonts.len() as u32);
    for f in fonts {
        w.bytes.extend_from_slice(&f.0.to_le_bytes());
    }
    body(&mut w);
    w.bytes
}

#[test]
fn text_is_measured_laid_out_and_outlined_by_the_drawing_engine() {
    let fonts = fonts();
    let measure = services::text_service(&text_request(text_op::MEASURE, &fonts, |w| {
        w.str(Some("Hello"));
        w.f32(40.0);
        w.f32(0.0);
        w.str(Some("Roboto"));
        w.bool(true);
        w.u32(0);
    }))
    .unwrap();
    let width = f32::from_le_bytes(measure[8..12].try_into().unwrap());
    assert!(width > 80.0 && width < 120.0, "'Hello' at 40 is about 100 units wide in Roboto: {width}");
    let layout = services::text_service(&text_request(text_op::LAYOUT, &fonts, |w| {
        w.f32(150.0);
        w.f32(f32::NAN);
        w.u32(0);
        w.u32(0);
        w.u32(0);
        w.f32(1.0);
        w.f32(0.0);
        w.u32(0);
        w.str(Some("\u{2026}"));
        w.bool(true);
        w.u32(0);
        w.u32(0);
        w.u32(1);
        w.str(Some("one two three four"));
        w.str(None);
        w.f32(24.0);
        w.f32(0.0);
    }))
    .unwrap();
    assert_eq!(&layout[0..4], b"CBTL");
    let missing = services::text_service(&text_request(text_op::MISSING, &fonts, |w| {
        w.str(Some("a\u{4e00}b"));
        w.str(Some("Roboto"));
    }))
    .unwrap();
    assert_eq!(u32::from_le_bytes(missing[8..12].try_into().unwrap()), 1, "Roboto lacks the CJK character");
    assert_eq!(u32::from_le_bytes(missing[12..16].try_into().unwrap()), 1, "at byte 1");
    assert!(services::text_service(&text_request(text_op::MEASURE, &[Handle(5)], |_| {})).is_err(), "an unknown font handle is refused");
}

/// Two overlapping squares as one geometry request.
fn squares(op: u16, parameters: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(magic::GEOMETRY);
    w.u16(magic::VERSION);
    w.u16(op);
    w.f64(f64::NAN);
    w.u32(2);
    for x in [0.0f32, 5.0] {
        w.u32(0);
        w.u32(1);
        w.f32(x);
        w.f32(0.0);
        w.bool(true);
        w.u32(3);
        for (px, py) in [(x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)] {
            w.u8(0);
            w.f32(px);
            w.f32(py);
        }
    }
    parameters(&mut w);
    w.bytes
}

/// The smallest and largest x of a one-contour, lines-only geometry answer.
fn x_range(answer: &[u8]) -> (f32, f32) {
    let f = |at: usize| f32::from_le_bytes(answer[at..at + 4].try_into().unwrap());
    let mut xs = vec![f(16)];
    let segments = u32::from_le_bytes(answer[25..29].try_into().unwrap()) as usize;
    for k in 0..segments {
        let at = 29 + k * 9;
        assert_eq!(answer[at], 0, "a line");
        xs.push(f(at + 1));
    }
    (xs.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(f32::NEG_INFINITY, f32::max))
}

#[test]
fn geometry_is_combined_natively() {
    let union = services::geometry_service(&squares(3, |w| w.u32(0))).unwrap();
    let intersection = services::geometry_service(&squares(3, |w| w.u32(1))).unwrap();
    assert_eq!(&union[0..4], b"CBGM");
    // One contour each: the union spans x 0..15, the intersection x 5..10.
    assert_eq!(u32::from_le_bytes(union[12..16].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(intersection[12..16].try_into().unwrap()), 1);
    assert_eq!(x_range(&union), (0.0, 15.0));
    assert_eq!(x_range(&intersection), (5.0, 10.0));
    assert!(services::geometry_service(&squares(9, |_| {})).is_err(), "an operation the managed side does itself is refused");
}

#[test]
fn a_description_renders_to_pixels_on_the_calling_thread() {
    let gpu = match services::service_gpu() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            return;
        }
    };
    let fonts = fonts();
    let set = services::font_set(&fonts).unwrap();
    let read = services::read_description(&fixture("basic-shapes"), &set).unwrap();
    let request = RenderRequest { width: 160, height: 120, what: 0, meaning: 0, include_background: true, safe_area_overlay: true, debug_overlay: true, layer: None };
    let pixels = services::render_drawing(&gpu, read.clone(), &set, &request).unwrap();
    assert_eq!(pixels.len(), 160 * 120 * 4);
    let distinct: std::collections::HashSet<[u8; 4]> = pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    assert!(distinct.len() > 20, "a drawing, not a flat colour ({} colours)", distinct.len());
    let mask = services::render_drawing(&gpu, read.clone(), &set, &RenderRequest { what: 1, meaning: 2, ..request.clone() }).unwrap();
    assert_eq!(mask.len(), 160 * 120 * 4);
    let map = services::ownership_map(read, &set, 80, 60, None).unwrap();
    assert_eq!(u32::from_le_bytes(map[0..4].try_into().unwrap()), 80);
    assert!(u32::from_le_bytes(map[8..12].try_into().unwrap()) >= 5, "the elements own pixels");
}

#[test]
fn an_svg_part_is_measured_where_the_drawing_draws_it() {
    let fonts = fonts();
    let set = services::font_set(&fonts).unwrap();
    let blob = fixture("svg-lottie-captions");
    let read = || services::read_description(&blob, &set).unwrap();
    // Element 1 is the document fitted into (20, 20, 600, 450); its "dot" part is drawn inside that box
    let dot = services::svg_part_bounds(read(), &set, 1, "dot").unwrap().expect("the dot draws");
    assert!(dot.width > 0.0 && dot.height > 0.0, "{dot:?}");
    assert!(dot.x >= 20.0 - 1.0 && dot.y >= 20.0 - 1.0 && dot.x + dot.width <= 620.0 + 1.0 && dot.y + dot.height <= 470.0 + 1.0, "{dot:?}");
    // The same document on its own element 2 is fitted elsewhere, so the same part is somewhere else
    let other = services::svg_part_bounds(read(), &set, 2, "dot").unwrap();
    assert_ne!(other.map(|r| (r.x, r.y)), Some((dot.x, dot.y)));
    assert!(services::svg_part_bounds(read(), &set, 1, "absent").unwrap().is_none(), "an unknown part has no bounds");
    assert!(services::svg_part_bounds(read(), &set, 999, "dot").unwrap().is_none(), "an unknown element has no bounds");
}
