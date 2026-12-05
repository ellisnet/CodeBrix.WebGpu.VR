//! Host tests of coverage text's edge cases (Not in C#): what lies under a run
//! ([`TextBackdrop::Page`] - the browser version's page through a transparent canvas: plain
//! coverage, exact through that version's page compose, modelled here -, an output's opaque
//! clear colour, an opaque rectangle in the run's own group or below it, a later
//! shape over that rectangle, a fade's group, many rectangles in a frame), overlapping glyphs of
//! a run merged into one mask (exactly a browser's glyph-by-glyph sRGB-value blend), the rectangle test of
//! the renderer (a closed triangle and a bowtie are not rectangles), the pen snap on both sides of
//! the origin, runs off the output and at positions that are not numbers, a glyph larger than a
//! page, the edge correction where text and background luminances meet, and the cost of a frame
//! of many rectangles with one coverage label.
//!
//! The text tests read Roboto from CODEBRIX_HMD_ANIMATION_TEST_FONTS (a folder holding
//! Roboto/Roboto-Regular.ttf), else from the repository's tests/assets/fonts/, and pass with a line
//! saying so when it is not there.

use std::path::PathBuf;

use codebrix_hmd_gpu::text::GlyphBitmap;
use kurbo::{Affine, BezPath, Point, Rect, RoundedRect};
use peniko::{Brush, Fill};

use crate::rendering::core::build::{device_rect, merge_coverage, snap_pen, Builder, Op, PLAIN};
use crate::rendering::core::coverage_blend::{coverage_pixel, linear_to_srgb, over};
use crate::rendering::core::glyph_pages::{GlyphKey, GlyphPages};
use crate::rendering::core::paint::srgb_to_linear;
use crate::rendering::{TextBackdrop, VectorScene};
use crate::shapes::TextShapeOptions;
use crate::text::{CoverageBackground, FontRegistry, TextLayoutEngine, TextRendering};
use crate::{Color, DrawingSession, DrawingSessionOptions, SessionRenderOptions};

fn roboto() -> Option<FontRegistry> {
    let root = match std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts"),
    };
    let path = root.join("Roboto").join("Roboto-Regular.ttf");
    match std::fs::read(&path) {
        Ok(bytes) => {
            let fonts = FontRegistry::new();
            fonts.register_font(bytes, None).unwrap();
            Some(fonts)
        }
        Err(_) if std::env::var("CODEBRIX_HMD_ANIMATION_TEST_FONTS").is_ok() => panic!("CODEBRIX_HMD_ANIMATION_TEST_FONTS is set, but {} cannot be read", path.display()),
        Err(_) => {
            eprintln!("SKIPPED: no test font at {} (set CODEBRIX_HMD_ANIMATION_TEST_FONTS)", path.display());
            None
        }
    }
}

fn built_with(scene: &VectorScene, w: u32, h: u32, backdrop: TextBackdrop) -> Builder {
    let mut b = Builder::default();
    b.backdrop = backdrop;
    b.build(scene, w, h);
    b
}

fn built(scene: &VectorScene, w: u32, h: u32) -> Builder {
    built_with(scene, w, h, TextBackdrop::Unknown)
}

fn backs(b: &Builder) -> Vec<[i32; 3]> {
    b.glyph_instances.iter().map(|g| [g.back[0], g.back[1], g.back[2]].map(|c| (c * 255.0).round() as i32)).collect()
}

fn solid(r: u8, g: u8, b: u8) -> Brush {
    Brush::Solid(peniko::Color::from_rgb8(r, g, b))
}

/// The browser version's last pass for a transparent canvas (its host's page_compose.rs
/// `compose_pixel`, modelled here), then the browser's composite over the page in sRGB-encoded
/// values: the reference [`TextBackdrop::Page`]'s plain coverage is checked against.
fn on_page(p: [f32; 4], page: [f32; 3]) -> [f32; 3] {
    if p[3] <= 0.0 {
        return page;
    }
    let channel = |c: f32| linear_to_srgb((c / p[3]).clamp(0.0, 1.0)) * p[3];
    let c = [channel(p[0]), channel(p[1]), channel(p[2])];
    [0, 1, 2].map(|i| c[i] + page[i] * (1.0 - p[3]))
}

const PLAIN_BACK: [i32; 3] = [-255, -255, -255];

#[test]
fn text_over_the_page_through_a_transparent_canvas_is_plain_and_exactly_the_browsers_blend_over_any_page() {
    let Some(fonts) = roboto() else { return };
    //Arrange: nothing drawn in the layer under the label, the backdrop Page.
    let layout = TextLayoutEngine::layout(&fonts, "Axis 12.5", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 40.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    //Act
    let b = built_with(&scene, 400, 200, TextBackdrop::Page);
    //Assert: plain coverage, and plain coverage through the page compose is the browser's blend.
    assert!(backs(&b).iter().all(|p| *p == PLAIN_BACK), "{:?}", backs(&b)[0]);
    assert_eq!(PLAIN, [-1.0; 3]);
    let mut worst = 0.0f32;
    for (c, page) in [([0.0f32, 0.0, 0.0], [1.0f32, 1.0, 1.0]), ([1.0, 1.0, 1.0], [0.07, 0.08, 0.1]), ([0.08, 0.16, 0.55], [0.95, 0.9, 0.8]), ([1.0, 0.85, 0.2], [0.3, 0.6, 0.9])] {
        for i in 0..=255u32 {
            let a = i as f32 / 255.0;
            let shown = on_page(coverage_pixel([c[0], c[1], c[2], 1.0], [-1.0; 3], a), page);
            for k in 0..3 {
                worst = worst.max((shown[k] - (c[k] * a + page[k] * (1.0 - a))).abs());
            }
        }
    }
    assert!(worst <= 1.0 / 255.0, "plain coverage over the page misses the browser's blend by {} / 255", worst * 255.0);
    // The correction would have been applied twice there (the defect this guards against).
    let twice = on_page(coverage_pixel([0.0, 0.0, 0.0, 1.0], [1.0; 3], 0.467), [1.0; 3])[0];
    assert!((twice - (1.0 - 0.467)).abs() > 40.0 / 255.0, "a correction for a linear composite is far too dark over the page: {twice}");
}

#[test]
fn the_backdrop_of_a_canvas_is_the_page_or_its_clear_colour() {
    assert_eq!(TextBackdrop::of_canvas(true, [0.0; 4]), TextBackdrop::Page, "a transparent canvas cleared to transparent");
    assert_eq!(TextBackdrop::of_canvas(false, [0.0, 0.0, 0.0, 1.0]), TextBackdrop::Color(Color::from_rgb(0, 0, 0)), "an opaque canvas's default clear");
    assert_eq!(TextBackdrop::of_canvas(true, [1.0, 1.0, 1.0, 1.0]), TextBackdrop::Color(Color::from_rgb(255, 255, 255)), "a transparent canvas cleared to opaque white");
    assert_eq!(TextBackdrop::of_canvas(false, [0.2158605, 0.2158605, 0.2158605, 1.0]), TextBackdrop::Color(Color::from_rgb(128, 128, 128)), "linear clear colours are encoded");
    assert_eq!(TextBackdrop::of_canvas(true, [0.1, 0.1, 0.1, 0.5]), TextBackdrop::Unknown, "half transparent: not one known colour");
}

#[test]
fn with_nothing_in_the_layer_under_it_a_run_follows_the_backdrop() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "12.5", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 40.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Color(Color::from_rgb(10, 20, 30)))).iter().all(|p| *p == [10, 20, 30]), "an opaque canvas's clear colour");
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Unknown)).iter().all(|p| *p == [255, 255, 255]), "not known: the tint's white for black text");
    // An explicit choice wins over the backdrop.
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 40.0)), peniko::Color::BLACK, TextRendering::Coverage(CoverageBackground::FromTint));
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Page)).iter().all(|p| *p == [255, 255, 255]));
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 40.0)), peniko::Color::BLACK, TextRendering::Coverage(CoverageBackground::Page));
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Color(Color::WHITE))).iter().all(|p| *p == PLAIN_BACK));
}

#[test]
fn an_in_layer_rectangle_wins_over_the_backdrop_and_a_later_shape_over_it_does_not_count_as_it() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Tooltip", 12.0, None, None).unwrap();
    // A plot background in the layer, over the Page backdrop: corrected for it.
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(250, 250, 250), None, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 55.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Page)).iter().all(|p| *p == [250, 250, 250]));
    // A later opaque ROUNDED card over the text: the card (its path holds the text).
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(32, 32, 32), None, &RoundedRect::new(10.0, 40.0, 200.0, 90.0, 6.0));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 55.0)), peniko::Color::from_rgb8(230, 230, 230), TextRendering::COVERAGE);
    let picked = backs(&built(&scene, 400, 200));
    assert!(picked.iter().all(|p| *p == [32, 32, 32]), "light text on a dark rounded card: the card's colour: {:?}", picked[0]);
    // A later rectangle that holds only part of the text is passed over: the full-size rectangle.
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(0, 0, 160), None, &Rect::new(10.0, 40.0, 40.0, 90.0));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 55.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert!(backs(&built_with(&scene, 400, 200, TextBackdrop::Page)).iter().all(|p| *p == [255, 255, 255]));
}

#[test]
fn inside_an_offscreen_group_its_own_rectangle_is_found_first_and_below_it_the_one_under_the_group() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Tooltip", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(20, 20, 40), None, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.push_layer(peniko::BlendMode::default(), 0.9, Affine::IDENTITY, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(10.0, 40.0, 200.0, 90.0));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 55.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    scene.draw_text_layout(&layout, Affine::translate((220.0, 55.0)), peniko::Color::WHITE, TextRendering::COVERAGE);
    scene.pop_layer();
    let b = built_with(&scene, 400, 200, TextBackdrop::Page);
    let picked = backs(&b);
    let n = picked.len() / 2;
    assert!(picked[..n].iter().all(|p| *p == [255, 255, 255]), "the box in the group: {:?}", picked[0]);
    assert!(picked[n..].iter().all(|p| *p == [20, 20, 40]), "under the group: the page rectangle: {:?}", picked[n]);
}

#[test]
fn a_fading_session_keeps_its_background_for_its_text() {
    let Some(fonts) = roboto() else { return };
    let mut s = DrawingSession::new(DrawingSessionOptions { calibration_size: (400, 200), layer_opacity: 255, background_fill_color: Color::from_rgb(128, 128, 128), fonts: Some(fonts.clone()), ..Default::default() });
    s.add_layer("T", Color::BLACK);
    s.draw_text("Fade", 20.0, 50.0, 12.0, TextShapeOptions { color: Some(Color::BLACK), rendering: TextRendering::COVERAGE, ..Default::default() }).unwrap();
    let back = |opacity: f32| {
        let mut scene = VectorScene::new();
        s.render_with(&mut scene, 400, 200, &SessionRenderOptions { include_background: true, opacity, ..Default::default() });
        backs(&built_with(&scene, 400, 200, TextBackdrop::Page))[0]
    };
    assert_eq!(back(0.99), [128, 128, 128]);
    assert_eq!(back(1.0), [128, 128, 128]);
}

#[test]
fn a_background_is_found_under_any_number_of_later_rectangles_elsewhere_and_cheaply() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Axis", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(128, 128, 128), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
    for i in 0..600 {
        let x = (i % 60) as f64 * 10.0;
        let y = 300.0 + (i / 60) as f64 * 10.0;
        scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(10, 100, 200), None, &Rect::new(x, y, x + 8.0, y + 8.0));
    }
    scene.draw_text_layout(&layout, Affine::translate((20.0, 50.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert!(backs(&built(&scene, 800, 600)).iter().all(|p| *p == [128, 128, 128]), "the grey background after 600 other rectangles");
    // The cost: 40,000 rectangles and one label, as outlines and as coverage text.
    let make = |rendering: TextRendering| {
        let mut scene = VectorScene::new();
        for i in 0..40_000 {
            let x = (i % 200) as f64 * 4.0;
            let y = (i / 200) as f64 * 3.0;
            scene.fill(Fill::NonZero, Affine::IDENTITY, &solid((i % 255) as u8, 100, 200), None, &Rect::new(x, y, x + 4.0, y + 3.0));
        }
        scene.draw_text_layout(&layout, Affine::translate((20.0, 50.0)), peniko::Color::BLACK, rendering);
        scene
    };
    let (outlines, coverage) = (make(TextRendering::Outlines), make(TextRendering::COVERAGE));
    let (mut b1, mut b2) = (Builder::default(), Builder::default());
    b1.build(&outlines, 800, 600);
    b2.build(&coverage, 800, 600);
    let time = |b: &mut Builder, s: &VectorScene| {
        let t = std::time::Instant::now();
        for _ in 0..5 {
            b.build(s, 800, 600);
        }
        t.elapsed().as_secs_f64() / 5.0
    };
    let (t_outlines, t_coverage) = (time(&mut b1, &outlines), time(&mut b2, &coverage));
    println!("40k rectangles: build {:.2} ms with the label as outlines, {:.2} ms as coverage text", t_outlines * 1e3, t_coverage * 1e3);
    // An optimised build (what ships) within half as much again; an unoptimised test build within
    // twice (its per-draw bookkeeping is not inlined).
    let limit = if cfg!(debug_assertions) { 2.0 } else { 1.5 };
    assert!(t_coverage < t_outlines * limit, "one coverage label makes a 40k-rectangle frame {:.2}x slower to build", t_coverage / t_outlines);
}

fn triangle(w: f64, h: f64) -> BezPath {
    let mut p = BezPath::new();
    p.move_to((0.0, 0.0));
    p.line_to((w, 0.0));
    p.line_to((w, h));
    p.line_to((0.0, 0.0));
    p.close_path();
    p
}

#[test]
fn a_closed_triangle_and_a_bowtie_are_not_rectangles_and_a_rectangle_still_is() {
    // The renderer's rectangle test (clips, folded groups, the automatic background).
    let tri = triangle(400.0, 200.0);
    assert_eq!(device_rect(tri.elements(), Affine::IDENTITY), None, "a closed triangle with its first point repeated");
    let mut bowtie = BezPath::new();
    bowtie.move_to((0.0, 0.0));
    bowtie.line_to((100.0, 0.0));
    bowtie.line_to((0.0, 50.0));
    bowtie.line_to((100.0, 50.0));
    bowtie.close_path();
    assert_eq!(device_rect(bowtie.elements(), Affine::IDENTITY), None, "a bowtie through the four corners");
    let mut two = BezPath::new();
    two.move_to((0.0, 0.0));
    two.line_to((10.0, 0.0));
    two.move_to((10.0, 10.0));
    two.line_to((0.0, 10.0));
    assert_eq!(device_rect(two.elements(), Affine::IDENTITY), None, "two contours");
    use kurbo::Shape;
    let rect: Vec<_> = Rect::new(1.0, 2.0, 11.0, 7.0).path_elements(0.1).collect();
    assert_eq!(device_rect(&rect, Affine::translate((1.0, 1.0)) * Affine::scale(2.0)), Some(Rect::new(3.0, 5.0, 23.0, 15.0)));
    let mut five = BezPath::new();
    five.move_to((0.0, 0.0));
    five.line_to((0.0, 5.0));
    five.line_to((9.0, 5.0));
    five.line_to((9.0, 0.0));
    five.line_to((0.0, 0.0));
    five.close_path();
    assert_eq!(device_rect(five.elements(), Affine::IDENTITY), Some(Rect::new(0.0, 0.0, 9.0, 5.0)), "a rectangle closed by a line back to its start");
    assert_eq!(device_rect(&rect, Affine::rotate(0.3)), None, "turned");
}

#[test]
fn a_triangle_clip_whose_box_holds_the_canvas_clips_and_is_no_background() {
    let mut scene = VectorScene::new();
    scene.push_clip_layer(Affine::IDENTITY, &triangle(400.0, 200.0));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(200, 0, 0), None, &Rect::new(0.0, 0.0, 400.0, 200.0));
    scene.pop_layer();
    let b = built(&scene, 400, 200);
    assert_eq!(b.ops.iter().filter(|o| matches!(o, Op::ClipPush { .. })).count(), 1, "the triangle clips");
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "12.5", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(0, 0, 160), None, &triangle(400.0, 200.0));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 150.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert!(backs(&built(&scene, 400, 200)).iter().all(|p| *p != [0, 0, 160]), "the text is beside the triangle, not over it");
}

#[test]
fn the_pen_snap_is_the_same_either_side_of_the_origin() {
    let rel = |n: f64| {
        let (x, y, s) = snap_pen(Point::new(n + 0.125, n + 0.5));
        (x - n as i64, y - n as i64, s)
    };
    assert_eq!(rel(10.0), rel(-10.0));
    assert_eq!(rel(0.0), rel(-3.0));
}

#[test]
fn a_run_off_the_canvas_rasterises_nothing_and_one_at_no_number_is_not_drawn() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Off screen text", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((5000.0, 5000.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    let b = built(&scene, 400, 200);
    assert_eq!((b.stats.glyphs_rasterized, b.stats.glyph_atlas_pages), (0, 0));
    for x in [f64::NAN, f64::INFINITY] {
        let mut scene = VectorScene::new();
        scene.draw_text_layout(&layout, Affine::translate((x, 50.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
        let b = built(&scene, 400, 200);
        assert!(b.glyph_instances.is_empty() && b.ops.is_empty(), "x = {x}: drawn");
    }
}

#[test]
fn a_glyph_larger_than_a_page_makes_no_page_and_is_not_rasterised_again() {
    let mut pages = GlyphPages::default();
    let key = GlyphKey { face: 1, glyph: 1, size: 64, step: 0, merged: 0 };
    let mut made = 0;
    for frame in 1..=3 {
        pages.begin_frame(frame);
        let placed = pages.glyph(key, || {
            made += 1;
            GlyphBitmap { width: 2000, height: 10, left: 0, top: 0, coverage: vec![255; 20_000] }
        });
        pages.end_frame();
        assert!(placed.is_none());
    }
    assert_eq!((pages.pages.len(), made), (0, 1), "no page, rasterised once");
}

#[test]
fn the_correction_is_continuous_where_text_and_background_luminances_meet() {
    let red = [1.0f32, 0.0, 0.0, 1.0];
    let grey = |dy: f32| {
        let g = linear_to_srgb(0.2126 + dy);
        [g, g, g]
    };
    let above = coverage_pixel(red, grey(2e-4), 0.05)[3];
    let below = coverage_pixel(red, grey(5e-5), 0.05)[3];
    let across = coverage_pixel(red, grey(-2e-4), 0.05)[3];
    assert!(above < 0.2 && below < 0.2 && across < 0.2, "faint coverage stays faint: {above} {below} {across}");
    assert!((above - below).abs() < 0.02 && (above - across).abs() < 0.02, "no jump: {above} {below} {across}");
    // Still exact over that background, in every channel.
    for dy in [2e-4f32, 5e-5, -2e-4] {
        for i in 0..=255u32 {
            let a = i as f32 / 255.0;
            let shown = over(coverage_pixel(red, grey(dy), a), grey(dy));
            let g = grey(dy);
            for k in 0..3 {
                assert!((shown[k] - (red[k] * a + g[k] * (1.0 - a))).abs() <= 0.5 / 255.0);
            }
        }
    }
    // The faint edge of a second glyph over the first glyph's red stem stays red.
    let shown = over(coverage_pixel(red, grey(2e-4), 0.05), [1.0, 0.0, 0.0]);
    assert!(shown[1] < 0.1, "{shown:?}");
}

#[test]
fn merged_coverage_corrected_once_is_exactly_the_browsers_glyph_by_glyph_blend() {
    let pairs: [([f32; 3], [f32; 3]); 4] = [
        ([20.0 / 255.0, 40.0 / 255.0, 140.0 / 255.0], [1.0, 1.0, 1.0]),
        ([250.0 / 255.0, 220.0 / 255.0, 120.0 / 255.0], [24.0 / 255.0, 26.0 / 255.0, 36.0 / 255.0]),
        ([90.0 / 255.0, 10.0 / 255.0, 20.0 / 255.0], [128.0 / 255.0, 150.0 / 255.0, 180.0 / 255.0]),
        ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
    ];
    let mut worst = 0.0f32;
    for (c, b) in pairs {
        for i in 0..=20u32 {
            for j in 0..=20u32 {
                let (a1, a2) = (i * 255 / 20, j * 255 / 20);
                // The two glyphs' coverage bytes in one texel, merged as the builder merges them.
                let merged = merge_coverage(&[(vec![a1 as u8], 0, 0, 1, 1), (vec![a2 as u8], 0, 0, 1, 1)]).coverage[0] as f32 / 255.0;
                let (f1, f2) = (a1 as f32 / 255.0, a2 as f32 / 255.0);
                let r1: [f32; 3] = [0, 1, 2].map(|k| c[k] * f1 + b[k] * (1.0 - f1));
                let browser: [f32; 3] = [0, 1, 2].map(|k| c[k] * f2 + r1[k] * (1.0 - f2));
                let ours = over(coverage_pixel([c[0], c[1], c[2], 1.0], b, merged), b);
                for k in 0..3 {
                    worst = worst.max((ours[k] - browser[k]).abs());
                }
            }
        }
    }
    assert!(worst <= 1.5 / 255.0, "overlapping glyphs miss the browser's blend by {} / 255", worst * 255.0);
    // The merged bitmap's place: the union of its members'.
    let m = merge_coverage(&[(vec![255; 4], 0, -2, 2, 2), (vec![100; 4], 1, -1, 2, 2)]);
    assert_eq!((m.left, m.top, m.width, m.height), (0, -2, 3, 3));
    assert_eq!(m.coverage, vec![255, 255, 0, 255, 255, 100, 0, 100, 100]);
}

#[test]
fn glyphs_of_a_run_whose_ink_shares_pixels_are_one_merged_mask_kept_in_the_atlas() {
    let Some(fonts) = roboto() else { return };
    let (_, face) = fonts.resolve(None).unwrap();
    let l = face.glyph_for_char('l').unwrap();
    // Two "l"s half a pixel apart (their stems share pixels) and one far away.
    let mut scene = VectorScene::new();
    let run = scene.begin_glyph_run(CoverageBackground::Auto);
    scene.push_run_glyph(&face, l, 10.0, 30.0, 12.0, [0.0, 0.0, 0.0, 1.0]);
    scene.push_run_glyph(&face, l, 10.5, 30.0, 12.0, [0.0, 0.0, 0.0, 1.0]);
    scene.push_run_glyph(&face, l, 60.0, 30.0, 12.0, [0.0, 0.0, 0.0, 1.0]);
    scene.end_glyph_run(run, Affine::IDENTITY);
    let mut b = built(&scene, 200, 100);
    assert_eq!(b.glyph_instances.len(), 2, "the two overlapping glyphs are one mask");
    assert_eq!(b.stats.coverage_glyphs, 3);
    let first = b.stats.glyphs_rasterized;
    b.build(&scene, 200, 100);
    assert_eq!(b.stats.glyphs_rasterized, 0, "the merged mask is kept: a still frame makes nothing");
    assert!(first >= 3, "the members and the merged mask");
    // In two colours they are not merged (each glyph its own colour).
    let mut scene = VectorScene::new();
    let run = scene.begin_glyph_run(CoverageBackground::Auto);
    scene.push_run_glyph(&face, l, 10.0, 30.0, 12.0, [0.0, 0.0, 0.0, 1.0]);
    scene.push_run_glyph(&face, l, 10.5, 30.0, 12.0, [1.0, 0.0, 0.0, 1.0]);
    scene.end_glyph_run(run, Affine::IDENTITY);
    assert_eq!(built(&scene, 200, 100).glyph_instances.len(), 2);
    // Letters of ordinary text whose ink does not touch keep one entry per glyph.
    let layout = TextLayoutEngine::layout(&fonts, "1 2 3", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 40.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    assert_eq!(built(&scene, 200, 100).glyph_instances.len(), 3);
    let _ = srgb_to_linear(0.5);
}

#[test]
fn a_nearly_opaque_box_is_the_background_of_the_text_over_it() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "x = 3.25", 12.0, None, None).unwrap();
    let back_for = |alpha: u8| {
        let mut scene = VectorScene::new();
        scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(peniko::Color::from_rgba8(200, 220, 255, alpha)), None, &Rect::new(10.0, 20.0, 200.0, 70.0));
        scene.draw_text_layout(&layout, Affine::translate((20.0, 35.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
        backs(&built_with(&scene, 400, 200, TextBackdrop::Page))[0]
    };
    assert_eq!(back_for(0xF2), [200, 220, 255], "a tracker's box at 0xF2");
    assert_eq!(back_for(0xE6), [200, 220, 255], "at 0.9 and above");
    assert_eq!(back_for(0xE0), [255, 255, 255], "below 0.9: something under the text of no known colour - the tint's white");
}

#[test]
fn a_scene_tells_its_coverage_runs() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "12.5 kg", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 35.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    scene.draw_text_layout(&layout, Affine::translate((20.0, 65.0)), peniko::Color::BLACK, TextRendering::Outlines);
    scene.draw_text_layout(&layout, Affine::translate((20.0, 95.0)), peniko::Color::BLACK, TextRendering::Coverage(CoverageBackground::Page));
    let runs = scene.coverage_runs();
    assert_eq!(runs.len(), 2, "the outlines are fills");
    assert_eq!((runs[0].glyphs, runs[0].background), (6, CoverageBackground::Auto), "six glyphs with ink (the space has none)");
    assert_eq!(runs[1].background, CoverageBackground::Page);
    assert_eq!(runs[0].transform, Affine::translate((20.0, 35.0)));
}

#[test]
fn a_page_emptied_for_reuse_keeps_its_slot_and_takes_a_new_serial() {
    use crate::rendering::core::glyph_pages::{MAX_PAGES, PAGE_MAX};
    let bitmap = || GlyphBitmap { width: 99, height: 99, left: 0, top: -99, coverage: vec![200; 99 * 99] };
    let mut pages = GlyphPages::default();
    let per_page = (PAGE_MAX / 100) * (PAGE_MAX / 100);
    let mut g = 0u32;
    for frame in 1..=MAX_PAGES as u64 {
        pages.begin_frame(frame);
        for _ in 0..per_page {
            pages.glyph(GlyphKey { face: 1, glyph: g, size: 768, step: 0, merged: 0 }, bitmap).unwrap();
            g += 1;
        }
        pages.end_frame();
    }
    let slots: Vec<u64> = pages.pages.iter().map(|p| p.slot).collect();
    let serials: Vec<u64> = pages.pages.iter().map(|p| p.serial).collect();
    pages.begin_frame(10);
    let fresh = pages.glyph(GlyphKey { face: 2, glyph: 0, size: 768, step: 0, merged: 0 }, bitmap).unwrap();
    pages.end_frame();
    assert!(slots.contains(&fresh.slot), "the emptied page's texture slot is reused");
    assert!(!serials.contains(&fresh.page), "under a new serial (its texels changed)");
}

/// The colour Auto corrects a black label at (x, y) for, in a scene `draw` filled first.
fn auto_back(draw: impl Fn(&mut VectorScene), text: &str, at: (f64, f64), backdrop: TextBackdrop) -> Option<Vec<[i32; 3]>> {
    let fonts = roboto()?;
    let layout = TextLayoutEngine::layout(&fonts, text, 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    draw(&mut scene);
    scene.draw_text_layout(&layout, Affine::translate(at), peniko::Color::BLACK, TextRendering::COVERAGE);
    Some(backs(&built_with(&scene, 800, 600, backdrop)))
}

fn stroke(scene: &mut VectorScene, width: f64, color: (u8, u8, u8), shape: &impl kurbo::Shape) {
    scene.stroke(&kurbo::Stroke::new(width), Affine::IDENTITY, &solid(color.0, color.1, color.2), None, shape);
}

#[test]
fn a_box_and_its_own_outline_correct_the_text_for_the_box() {
    // The reproduction: fill a rectangle, stroke the same rectangle, text inside.
    let Some(picked) = auto_back(|s| {
        let r = Rect::new(10.0, 20.0, 300.0, 80.0);
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(250, 250, 240), None, &r);
        stroke(s, 1.0, (0, 0, 0), &r);
    }, "Annotation", (20.0, 40.0), TextBackdrop::Page) else { return };
    assert!(picked.iter().all(|p| *p == [250, 250, 240]), "{:?}", picked[0]);
}

#[test]
fn text_over_gridlines_and_series_lines_on_the_plot_background_is_corrected_for_the_background() {
    let Some(picked) = auto_back(|s| {
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
        for i in 0..40 {
            let x = 10.0 + i as f64 * 20.0;
            stroke(s, 1.0, (220, 220, 220), &kurbo::Line::new((x, 0.0), (x, 600.0)));
            stroke(s, 1.0, (220, 220, 220), &kurbo::Line::new((0.0, x), (800.0, x)));
        }
        let mut series = BezPath::new();
        series.move_to((0.0, 300.0));
        for i in 1..400 {
            series.line_to((i as f64 * 2.0, 300.0 - 250.0 * (i as f64 * 0.05).sin()));
        }
        stroke(s, 2.0, (31, 119, 180), &series);
        stroke(s, 1.0, (0, 0, 0), &Rect::new(0.5, 0.5, 799.5, 599.5));
    }, "Series 1 (peak 12.5)", (200.0, 60.0), TextBackdrop::Page) else { return };
    assert!(picked.iter().all(|p| *p == [255, 255, 255]), "{:?}", picked[0]);
}

#[test]
fn legend_entries_over_series_lines_are_corrected_for_the_legend_box_or_the_plot_background() {
    let plot = |s: &mut VectorScene, legend: bool| {
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(245, 245, 250), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
        stroke(s, 2.0, (200, 40, 40), &kurbo::Line::new((0.0, 50.0), (800.0, 70.0)));
        if legend {
            let b = Rect::new(150.0, 30.0, 400.0, 100.0);
            s.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &b);
            stroke(s, 1.0, (60, 60, 60), &b);
            stroke(s, 2.0, (200, 40, 40), &kurbo::Line::new((160.0, 55.0), (190.0, 55.0)));
        }
    };
    let Some(open) = auto_back(|s| plot(s, false), "Series A", (200.0, 50.0), TextBackdrop::Page) else { return };
    assert!(open.iter().all(|p| *p == [245, 245, 250]), "{:?}", open[0]);
    let boxed = auto_back(|s| plot(s, true), "Series A", (200.0, 50.0), TextBackdrop::Page).unwrap();
    assert!(boxed.iter().all(|p| *p == [255, 255, 255]), "{:?}", boxed[0]);
}

#[test]
fn text_in_a_pie_slice_is_corrected_for_the_slice_and_partly_on_a_bar_for_what_holds_it() {
    // A pie slice: a filled path that holds the label.
    let Some(picked) = auto_back(|s| {
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
        let mut slice = BezPath::new();
        slice.move_to((300.0, 300.0));
        slice.line_to((550.0, 300.0));
        slice.extend(kurbo::Arc::new((300.0, 300.0), (250.0, 250.0), 0.0, 1.2, 0.0).append_iter(0.1));
        slice.close_path();
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(44, 160, 44), None, &slice);
    }, "38 %", (420.0, 360.0), TextBackdrop::Page) else { return };
    assert!(picked.iter().all(|p| *p == [44, 160, 44]), "{:?}", picked[0]);
    // A label partly on a bar: the bar does not hold it, the background does.
    let picked = auto_back(|s| {
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(255, 255, 255), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
        s.fill(Fill::NonZero, Affine::IDENTITY, &solid(30, 30, 120), None, &Rect::new(100.0, 50.0, 130.0, 500.0));
    }, "label across", (110.0, 300.0), TextBackdrop::Page).unwrap();
    assert!(picked.iter().all(|p| *p == [255, 255, 255]), "{:?}", picked[0]);
}

#[test]
fn something_in_the_layer_under_the_text_without_a_fill_holding_it_is_never_plain() {
    // Text over a line alone, over the Page backdrop: in-layer content, no one colour - the tint.
    let Some(picked) = auto_back(|s| stroke(s, 2.0, (0, 0, 200), &kurbo::Line::new((0.0, 45.0), (800.0, 45.0))), "Over a line", (20.0, 40.0), TextBackdrop::Page) else { return };
    assert!(picked.iter().all(|p| *p == [255, 255, 255]), "{:?}", picked[0]);
    // Nothing in the layer under it: the backdrop (Page: plain).
    let picked = auto_back(|s| stroke(s, 2.0, (0, 0, 200), &kurbo::Line::new((0.0, 300.0), (800.0, 300.0))), "Over the page", (20.0, 40.0), TextBackdrop::Page).unwrap();
    assert!(picked.iter().all(|p| *p == PLAIN_BACK), "{:?}", picked[0]);
}

#[test]
fn a_cell_crowded_beyond_the_scan_limit_gives_the_in_layer_estimate_and_stays_cheap() {
    use crate::rendering::core::glyph_notes::SCAN_LIMIT;
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Label", 12.0, None, None).unwrap();
    // 30,000 opaque markers in one 64-pixel cell over the background, then labels.
    let make = |rendering: TextRendering| {
        let mut scene = VectorScene::new();
        scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(250, 250, 250), None, &Rect::new(0.0, 0.0, 800.0, 600.0));
        for i in 0..30_000 {
            let (x, y) = ((i % 60) as f64, ((i / 60) % 60) as f64);
            scene.fill(Fill::NonZero, Affine::IDENTITY, &solid(31, 119, 180), None, &kurbo::Circle::new((x + 1.0, y + 1.0), 1.0));
        }
        for k in 0..50 {
            scene.draw_text_layout(&layout, Affine::translate((5.0 + (k % 5) as f64 * 150.0, 30.0 + (k / 5) as f64 * 55.0)), peniko::Color::BLACK, rendering);
        }
        scene
    };
    let (outlines, coverage) = (make(TextRendering::Outlines), make(TextRendering::COVERAGE));
    let mut b = Builder::default();
    b.build(&coverage, 800, 600);
    let first = backs(&b)[0];
    assert_eq!(first, [255, 255, 255], "beyond {SCAN_LIMIT} fills in the label's cell: the in-layer estimate (the tint)");
    assert!(backs(&b).iter().skip(10).all(|p| *p == [250, 250, 250]), "labels in quiet cells find the background");
    let mut bo = Builder::default();
    bo.build(&outlines, 800, 600);
    let time = |b: &mut Builder, s: &VectorScene| {
        let t = std::time::Instant::now();
        for _ in 0..3 {
            b.build(s, 800, 600);
        }
        t.elapsed().as_secs_f64() / 3.0
    };
    let (t_outlines, t_coverage) = (time(&mut bo, &outlines), time(&mut b, &coverage));
    println!("30k markers and 50 labels: build {:.2} ms as outlines, {:.2} ms as coverage text", t_outlines * 1e3, t_coverage * 1e3);
    let limit = if cfg!(debug_assertions) { 2.0 } else { 1.5 };
    assert!(t_coverage < t_outlines * limit, "{:.2}x", t_coverage / t_outlines);
}
