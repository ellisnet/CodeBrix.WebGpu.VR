//! Host tests of COVERAGE TEXT (Not in C#): the edge correction against a browser's sRGB-value
//! blend (coverage_blend.rs, the CPU mirror of glyphs.wgsl) and against the alpha-only curve of
//! grey text; the background a colour implies; the quarter turns, the pen snapping and the turned
//! placement (a turned upright mask is the turned glyph's own coverage); the placement on whole
//! device pixels at ratios 1, 1.25 and 2 from ONE session (the ratio enters when the scene is
//! drawn); the subpixel steps; the glyph atlas's pages (packing, growth, reuse of the least
//! recently used page, never one used in the frame, a still scene rasterising nothing); the
//! fallbacks to outlines; the recording order with clips; the automatic background; the
//! session's override; and that the default records exactly what outlines asked for by name
//! record (glyph outlines only).
//!
//! The text tests read Roboto from CODEBRIX_HMD_ANIMATION_TEST_FONTS (a folder holding
//! Roboto/Roboto-Regular.ttf), else from the repository's tests/assets/fonts/, and pass with a line
//! saying so when it is not there.

use std::path::PathBuf;

use codebrix_hmd_gpu::text::{rasterize_outline, GlyphBitmap, GlyphOutline, OutlineCommand};
use kurbo::{Affine, Point, Rect};
use peniko::{BlendMode, Brush, Compose, Fill, Mix};

use crate::rendering::core::build::{glyph_device_rect, quarter_turn, snap_pen, to_upright, Builder, Op};
use crate::rendering::core::coverage_blend::{coverage_pixel, linear_to_srgb, over, tint_background};
use crate::rendering::core::glyph_pages::{GlyphKey, GlyphPages, MAX_PAGES, PAGE_MAX, PAGE_START};
use crate::rendering::core::paint::srgb_to_linear;
use crate::rendering::VectorScene;
use crate::shapes::{TextShape, TextShapeOptions};
use crate::text::{CoverageBackground, FontRegistry, TextLayoutEngine, TextRendering, COVERAGE_TEXT_MAX_SIZE};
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

fn coverage() -> TextShapeOptions {
    TextShapeOptions { color: Some(Color::BLACK), rendering: TextRendering::COVERAGE, ..Default::default() }
}

fn encoded(v: [f32; 3]) -> [u8; 3] {
    v.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// A browser's blend of coverage `a` of a colour over a background, sRGB-encoded values (the reference).
fn browser(color: [f32; 3], back: [f32; 3], a: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| color[i] * a + back[i] * (1.0 - a))
}

/// The ALPHA-ONLY form of the correction for grey text (an alpha table over a fixed background,
/// the text's own colour kept): over white for dark text, over black for light text.
fn curve_alpha(color: [f32; 3], a: f32) -> f32 {
    let l = 0.2126 * srgb_to_linear(color[0]) + 0.7152 * srgb_to_linear(color[1]) + 0.0722 * srgb_to_linear(color[2]);
    let y = linear_to_srgb(l);
    if y <= 0.5 {
        (1.0 - srgb_to_linear(1.0 - a * (1.0 - y))) / (1.0 - l)
    } else {
        srgb_to_linear(a * y) / l
    }
}

#[test]
fn black_and_grey_text_over_white_end_as_the_browsers_blend_and_as_the_alpha_curve() {
    for grey in [0.0f32, 0.2, 0.4, 0.5] {
        let color = [grey, grey, grey, 1.0];
        for i in 0..=255u32 {
            //Arrange
            let a = i as f32 / 255.0;
            //Act
            let pixel = coverage_pixel(color, [1.0; 3], a);
            let shown = over(pixel, [1.0; 3]);
            //Assert
            let expected = browser([grey; 3], [1.0; 3], a);
            for c in 0..3 {
                assert!((shown[c] - expected[c]).abs() <= 0.5 / 255.0, "grey {grey}, coverage {i}: {shown:?} against the browser's {expected:?}");
            }
            assert!((pixel[3] - curve_alpha([grey; 3], a).clamp(0.0, 1.0)).abs() < 1e-5, "grey {grey}, coverage {i}: the alpha curve's alpha");
            assert!((pixel[0] - pixel[3] * srgb_to_linear(grey)).abs() < 1e-5, "the colour: the text's, premultiplied");
        }
    }
}

#[test]
fn light_text_over_black_ends_as_the_browsers_blend_and_as_the_alpha_curve() {
    for grey in [0.6f32, 0.8, 1.0] {
        for i in 0..=255u32 {
            let a = i as f32 / 255.0;
            let pixel = coverage_pixel([grey, grey, grey, 1.0], [0.0; 3], a);
            assert_eq!(encoded(over(pixel, [0.0; 3])), encoded(browser([grey; 3], [0.0; 3], a)), "grey {grey}, coverage {i}");
            assert!((pixel[3] - curve_alpha([grey; 3], a).clamp(0.0, 1.0)).abs() < 1e-5, "grey {grey}, coverage {i}");
        }
    }
}

#[test]
fn coloured_text_over_coloured_backgrounds_ends_as_the_browsers_blend_in_every_channel() {
    // Text colours of plots and labels over the backgrounds they sit on (a mid colour included).
    let colours = [[0.0, 0.0, 0.0], [0.2, 0.3, 0.8], [0.8, 0.1, 0.1], [0.1, 0.5, 0.2], [1.0, 1.0, 1.0], [1.0, 0.85, 0.2], [0.5, 0.5, 0.5]];
    let backs = [[1.0, 1.0, 1.0], [0.0, 0.0, 0.0], [0.5, 0.5, 0.5], [0.96, 0.96, 0.9], [0.12, 0.14, 0.2], [0.3, 0.6, 0.9]];
    let mut worst = 0.0f32;
    for color in colours {
        for back in backs {
            for i in 0..=255u32 {
                let a = i as f32 / 255.0;
                let shown = over(coverage_pixel([color[0], color[1], color[2], 1.0], back, a), back);
                let expected = browser(color, back, a);
                for c in 0..3 {
                    worst = worst.max((shown[c] - expected[c]).abs());
                }
            }
        }
    }
    assert!(worst <= 1.0 / 255.0, "the largest difference from the browser's blend: {} / 255", worst * 255.0);
    println!("coloured text: largest difference from the browser's blend {:.4} / 255", worst * 255.0);
}

#[test]
fn the_colours_alpha_and_no_coverage_are_taken_into_account() {
    //Act
    let half = coverage_pixel([0.0, 0.0, 0.0, 0.5], [1.0; 3], 1.0);
    let none = coverage_pixel([0.0, 0.0, 0.0, 1.0], [1.0; 3], 0.0);
    //Assert
    assert_eq!(encoded(over(half, [1.0; 3])), encoded(browser([0.0; 3], [1.0; 3], 0.5)), "half-transparent black: a coverage of one half");
    assert_eq!(none, [0.0; 4], "no coverage writes nothing");
}

#[test]
fn the_background_a_tint_implies_is_white_for_dark_text_and_black_for_light_text() {
    assert_eq!(tint_background([0.0, 0.0, 0.0, 1.0]), [1.0; 3]);
    assert_eq!(tint_background([0.2, 0.3, 0.8, 1.0]), [1.0; 3]);
    assert_eq!(tint_background([0.5, 0.5, 0.5, 1.0]), [1.0; 3], "an encoded luminance of one half: dark");
    assert_eq!(tint_background([0.9, 0.9, 0.9, 1.0]), [0.0; 3]);
    assert_eq!(tint_background([1.0, 0.85, 0.2, 1.0]), [0.0; 3], "a light yellow");
}

#[test]
fn quarter_turns_and_uniform_scales_are_recognised_and_everything_else_is_not() {
    let turn = |deg: f64| Affine::translate((5.5, 7.25)) * Affine::rotate(deg.to_radians()) * Affine::scale(1.25);
    assert_eq!(quarter_turn(turn(0.0)).map(|(q, s)| (q, (s * 1e6).round() / 1e6)), Some((0, 1.25)));
    assert_eq!(quarter_turn(turn(90.0)).map(|(q, _)| q), Some(1));
    assert_eq!(quarter_turn(turn(180.0)).map(|(q, _)| q), Some(2));
    assert_eq!(quarter_turn(turn(-90.0)).map(|(q, _)| q), Some(3));
    assert_eq!(quarter_turn(turn(270.0)).map(|(q, _)| q), Some(3));
    for t in [turn(30.0), turn(45.0), Affine::scale_non_uniform(1.0, 2.0), Affine::skew(0.2, 0.0), Affine::FLIP_X, Affine::scale(0.0)] {
        assert_eq!(quarter_turn(t), None, "{t:?}");
    }
}

#[test]
fn a_pen_is_snapped_to_a_quarter_pixel_along_the_line_and_a_whole_pixel_across() {
    assert_eq!(snap_pen(Point::new(10.0, 20.4)), (10, 20, 0));
    assert_eq!(snap_pen(Point::new(10.26, 20.6)), (10, 21, 1));
    assert_eq!(snap_pen(Point::new(10.5, 20.0)), (10, 20, 2));
    assert_eq!(snap_pen(Point::new(10.74, 20.0)), (10, 20, 3));
    assert_eq!(snap_pen(Point::new(10.9, 20.0)), (11, 20, 0), "the nearest quarter, here the next pixel");
    assert_eq!(snap_pen(Point::new(-0.25, 0.0)), (-1, 0, 3), "negative positions step the same way");
    // The upright frame of each quarter turn: the line runs along +x.
    let p = Point::new(3.0, 5.0);
    assert_eq!(to_upright(0, p), p);
    assert_eq!(to_upright(1, p), Point::new(5.0, -3.0));
    assert_eq!(to_upright(2, p), Point::new(-3.0, -5.0));
    assert_eq!(to_upright(3, p), Point::new(-5.0, 3.0));
}

/// A glyph outline (font units, y up) turned by a quarter turn about the pen, as the rasteriser's
/// commands in pixels at 1 unit = `scale` pixels.
fn turned_commands(face_outline: &[kurbo::PathEl], q: u8, scale: f64) -> GlyphOutline {
    // Upright pixel (x right, y down) = (fx s, -fy s); device = from_upright; the rasteriser takes
    // y up.
    let map = |p: Point| {
        let up = Point::new(p.x * scale, -p.y * scale);
        let d = match q {
            1 => Point::new(-up.y, up.x),
            2 => Point::new(-up.x, -up.y),
            3 => Point::new(up.y, -up.x),
            _ => up,
        };
        (d.x as f32, -(d.y as f32))
    };
    let commands = face_outline
        .iter()
        .map(|e| match *e {
            kurbo::PathEl::MoveTo(a) => {
                let (x, y) = map(a);
                OutlineCommand::MoveTo { x, y }
            }
            kurbo::PathEl::LineTo(a) => {
                let (x, y) = map(a);
                OutlineCommand::LineTo { x, y }
            }
            kurbo::PathEl::QuadTo(c, a) => {
                let ((cx, cy), (x, y)) = (map(c), map(a));
                OutlineCommand::QuadTo { cx, cy, x, y }
            }
            kurbo::PathEl::CurveTo(c0, c1, a) => {
                let ((c0x, c0y), (c1x, c1y), (x, y)) = (map(c0), map(c1), map(a));
                OutlineCommand::CurveTo { c0x, c0y, c1x, c1y, x, y }
            }
            kurbo::PathEl::ClosePath => OutlineCommand::Close,
        })
        .collect();
    GlyphOutline::from_commands(commands)
}

fn coverage_at(b: &GlyphBitmap, x: i64, y: i64) -> i32 {
    let (cx, cy) = (x - b.left as i64, y - b.top as i64);
    if cx < 0 || cy < 0 || cx >= b.width as i64 || cy >= b.height as i64 {
        return 0;
    }
    b.coverage[(cy * b.width as i64 + cx) as usize] as i32
}

#[test]
fn a_turned_upright_mask_is_the_turned_glyphs_own_coverage_and_the_shaders_corner_mapping_holds() {
    let Some(fonts) = roboto() else { return };
    let (_, face) = fonts.resolve(None).unwrap();
    let glyph = face.glyph_for_char('R').unwrap();
    let size = 14.0f32;
    let upright = crate::rendering::core::build::glyph_build_rasterize(&face, glyph, size, 0);
    for q in 0..4u8 {
        //Act
        let turned = rasterize_outline(&turned_commands(&face.outline(glyph).elements, q, (size / face.units_per_em) as f64), 1.0, 1.0, 0.0);
        let rect = glyph_device_rect(q, 0, 0, upright.left, upright.top, upright.width, upright.height);
        //Assert: every device pixel of the quad shows the upright texel the shader reads.
        let mut worst = 0;
        for dy in rect.y0 as i64 - 1..rect.y1 as i64 + 1 {
            for dx in rect.x0 as i64 - 1..rect.x1 as i64 + 1 {
                let u = to_upright(q, Point::new(dx as f64 + 0.5, dy as f64 + 0.5));
                let from_mask = if rect.contains(Point::new(dx as f64 + 0.5, dy as f64 + 0.5)) { coverage_at(&upright, u.x.floor() as i64, u.y.floor() as i64) } else { 0 };
                worst = worst.max((from_mask - coverage_at(&turned, dx, dy)).abs());
            }
        }
        assert!(worst <= 1, "quarter turn {q}: the turned mask differs from the turned glyph's coverage by {worst} / 255");
        // glyphs.wgsl: device corner k shows upright corner (k - q) mod 4.
        let (x0, y0) = (upright.left as f64, upright.top as f64);
        let (x1, y1) = (x0 + upright.width as f64, y0 + upright.height as f64);
        let up = [Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)];
        let dev = [Point::new(rect.x0, rect.y0), Point::new(rect.x1, rect.y0), Point::new(rect.x1, rect.y1), Point::new(rect.x0, rect.y1)];
        for k in 0..4usize {
            assert_eq!(to_upright(q, dev[k]), up[(k + 4 - q as usize) % 4], "quarter turn {q}, corner {k}");
        }
    }
}

/// A session of one black line of text at (x, y) in a 1280 x 720 calibration, drawn as coverage.
fn label_session(fonts: &FontRegistry, x: f32, y: f32, size: f32) -> DrawingSession {
    let mut s = DrawingSession::new(DrawingSessionOptions { calibration_size: (1280, 720), layer_opacity: 255, fonts: Some(fonts.clone()), ..Default::default() });
    s.add_layer("Text", Color::BLACK);
    s.draw_text("Axis 0.25 Hg", x, y, size, coverage()).unwrap();
    s
}

fn built(scene: &VectorScene, w: u32, h: u32) -> Builder {
    let mut b = Builder::default();
    b.build(scene, w, h);
    b
}

#[test]
fn glyphs_sit_on_whole_device_pixels_at_ratios_one_one_and_a_quarter_and_two_from_one_session() {
    let Some(fonts) = roboto() else { return };
    let session = label_session(&fonts, 100.3, 200.6, 12.0);
    for (ratio, w, h) in [(1.0f64, 1280u32, 720u32), (1.25, 1600, 900), (2.0, 2560, 1440)] {
        //Act: the SAME session drawn at three output sizes.
        let mut scene = VectorScene::new();
        session.render(&mut scene, w, h);
        let b = built(&scene, w, h);
        //Assert
        assert_eq!(scene.item_kinds(), "LGP", "ratio {ratio}: one coverage run (in the layer's group)");
        assert_eq!(b.ops.iter().filter(|o| matches!(o, Op::Glyphs { .. })).count(), 1);
        assert!(!b.glyph_instances.is_empty());
        assert!(b.stats.coverage_glyphs >= b.glyph_instances.len(), "glyphs whose ink touches are merged into one quad");
        for g in &b.glyph_instances {
            for v in g.rect.iter().chain(g.texel.iter()) {
                assert_eq!(v.fract(), 0.0, "ratio {ratio}: {g:?} is not on whole pixels");
            }
            assert_eq!(g.rect[2] - g.rect[0], g.texel[2] - g.texel[0], "drawn one texel to one pixel");
            assert_eq!(g.rect[3] - g.rect[1], g.texel[3] - g.texel[1]);
            assert_eq!(g.back, [1.0, 1.0, 1.0, 0.0], "black text: corrected for white, upright");
        }
        // The em size the glyphs were rasterised at is the size in DEVICE pixels.
        let em = (12.0 * ratio * 64.0).round() as u32;
        assert!(b.glyph_pages.glyph_count() > 0);
        assert!(b.glyph_pages.sizes().iter().all(|s| *s == em), "ratio {ratio}: rasterised at {} px: {:?}", 12.0 * ratio, b.glyph_pages.sizes());
    }
}

#[test]
fn every_glyph_is_within_half_a_pixel_across_and_an_eighth_along_of_its_exact_place() {
    let Some(fonts) = roboto() else { return };
    // One "l" moved by twentieths of a pixel on both axes: its quad's top and left follow the
    // EXACT position, rounded once (the baseline to a row, the pen to a quarter pixel - a step of
    // its own in the atlas), never the run's origin first.
    let layout = TextLayoutEngine::layout(&fonts, "l", 12.0, None, None).unwrap();
    let baseline = layout.lines()[0].baseline() as f64;
    let glyph_x = layout.clusters()[0].origin().x as f64;
    let mut tops = Vec::new();
    let mut steps = std::collections::BTreeSet::new();
    for i in 0..40 {
        let f = i as f64 / 20.0;
        let mut scene = VectorScene::new();
        scene.draw_text_layout(&layout, Affine::translate((10.0 + f, 30.0 - baseline + f)), peniko::Color::BLACK, TextRendering::COVERAGE);
        let b = built(&scene, 200, 100);
        let g = b.glyph_instances[0];
        assert_eq!(g.rect[1].fract(), 0.0);
        // The exact baseline is 30 + f: the quad's top less the glyph's own top is the row.
        tops.push((g.rect[1] as f64, 30.0 + f));
        let (pen_x, _, step) = snap_pen(to_upright(0, Point::new(10.0 + f + glyph_x, 30.0 + f)));
        let snapped = pen_x as f64 + step as f64 / 4.0;
        assert!((snapped - (10.0 + f + glyph_x)).abs() <= 0.125 + 1e-9, "the pen within an eighth of a pixel");
        steps.insert(step);
    }
    let offset = tops[0].0 - tops[0].1.round();
    for (top, exact) in &tops {
        assert!((top - offset - exact).abs() <= 0.5 + 1e-9, "the baseline within half a pixel: quad top {top}, exact baseline {exact}");
    }
    assert_eq!(steps.len(), 4, "the pen takes all four quarter-pixel steps");
    // Inside a run, pens a fraction of a pixel apart take different steps.
    let mut scene = VectorScene::new();
    let layout = TextLayoutEngine::layout(&fonts, "llll", 12.0, None, None).unwrap();
    scene.draw_text_layout(&layout, Affine::translate((10.0, 30.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    let b = built(&scene, 200, 100);
    assert!(b.stats.coverage_glyphs == 4 && !b.glyph_instances.is_empty());
    let mut used: Vec<u32> = b.glyph_pages.steps();
    used.sort();
    used.dedup();
    assert!(used.len() > 1, "pens a fraction of a pixel apart take more than one step: {used:?}");
}

fn bitmap(width: u32, height: u32) -> GlyphBitmap {
    GlyphBitmap { width, height, left: 0, top: -(height as i32), coverage: vec![200; (width * height) as usize] }
}

fn key(glyph: u32) -> GlyphKey {
    GlyphKey { face: 1, glyph, size: 12 * 64, step: 0, merged: 0 }
}

#[test]
fn the_glyph_atlas_packs_grows_and_starts_new_pages_and_a_still_frame_rasterises_nothing() {
    //Arrange
    let mut pages = GlyphPages::default();
    pages.begin_frame(1);
    //Act: glyphs of 100 x 100 texels: a page holds 100 of them at its largest.
    let mut made = 0;
    for g in 0..150u32 {
        pages.glyph(key(g), || {
            made += 1;
            bitmap(99, 99)
        });
    }
    pages.end_frame();
    let first = (pages.pages.len(), pages.pages[0].atlas.size(), pages.rasterized);
    pages.begin_frame(2);
    for g in 0..150u32 {
        pages.glyph(key(g), || panic!("a glyph kept is not rasterised again"));
    }
    pages.end_frame();
    //Assert
    assert_eq!(made, 150);
    assert_eq!(first, (2, (PAGE_MAX, PAGE_MAX), 150), "a full page at its largest, a second page");
    assert_eq!(pages.rasterized, 0, "a still frame rasterises nothing");
    const { assert!(PAGE_START < PAGE_MAX) };
}

#[test]
fn the_least_recently_used_page_is_reused_at_the_limit_never_one_used_in_the_frame() {
    //Arrange: MAX_PAGES full pages, page by page in frames 1, 2, ...
    let mut pages = GlyphPages::default();
    let per_page = (PAGE_MAX / 100) * (PAGE_MAX / 100);
    let mut g = 0u32;
    for frame in 1..=MAX_PAGES as u64 {
        pages.begin_frame(frame);
        for _ in 0..per_page {
            pages.glyph(key(g), || bitmap(99, 99)).unwrap();
            g += 1;
        }
        pages.end_frame();
    }
    let second = pages.pages.iter().find(|p| p.last_used == 2).unwrap().serial;
    //Act: a new frame uses the first glyph (page of frame 1) and needs a new page.
    pages.begin_frame(10);
    let first = pages.glyph(key(0), || panic!("kept")).unwrap();
    let fresh = pages.glyph(key(100_000), || bitmap(99, 99)).unwrap();
    pages.end_frame();
    //Assert
    assert_eq!(pages.pages.len(), MAX_PAGES, "the limit holds");
    assert_eq!(pages.evicted, 1);
    assert_ne!(fresh.page, first.page, "the page used in this frame is not taken");
    assert!(pages.pages.iter().all(|p| p.serial != second), "the least recently used page (of frame 2) was emptied under a new serial");
    assert!(pages.pages.iter().any(|p| p.serial == first.page), "the page of frame 1, used in this frame, is kept");
    let mut again = 0;
    pages.begin_frame(11);
    pages.glyph(key(per_page), || {
        again += 1;
        bitmap(99, 99)
    });
    assert_eq!(again, 1, "a glyph of the reused page is rasterised again when it is drawn again");
}

#[test]
fn a_frame_that_needs_more_pages_than_the_limit_gets_them_and_they_go_later() {
    let mut pages = GlyphPages::default();
    let per_page = (PAGE_MAX / 100) * (PAGE_MAX / 100);
    pages.begin_frame(1);
    for g in 0..per_page * (MAX_PAGES as u32 + 1) {
        pages.glyph(key(g), || bitmap(99, 99)).unwrap();
    }
    pages.end_frame();
    assert_eq!(pages.pages.len(), MAX_PAGES + 1, "every glyph of the frame kept");
    pages.begin_frame(2);
    pages.glyph(key(0), || panic!("kept"));
    pages.end_frame();
    assert_eq!(pages.pages.len(), MAX_PAGES, "the extra page went when a frame did not use it");
    assert!(pages.bytes() <= MAX_PAGES * (PAGE_MAX * PAGE_MAX) as usize);
}

#[test]
fn a_glyph_larger_than_a_page_is_refused() {
    let mut pages = GlyphPages::default();
    pages.begin_frame(1);
    assert!(pages.glyph(key(1), || bitmap(PAGE_MAX + 1, 4)).is_none());
}

#[test]
fn coverage_text_falls_back_to_outlines_where_it_does_not_apply() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Hg", 12.0, None, None).unwrap();
    let cases = [
        ("a turn of 30 degrees", Affine::translate((50.0, 50.0)) * Affine::rotate(0.5), true),
        ("an uneven scale", Affine::scale_non_uniform(1.0, 1.5), true),
        ("a skew", Affine::skew(0.3, 0.0), true),
        ("too large", Affine::scale((COVERAGE_TEXT_MAX_SIZE as f64 + 1.0) / 12.0), true),
        ("a quarter turn", Affine::translate((50.0, 50.0)) * Affine::rotate(-std::f64::consts::FRAC_PI_2), false),
        ("a uniform scale", Affine::scale(2.0), false),
    ];
    for (what, t, falls_back) in cases {
        //Act
        let mut scene = VectorScene::new();
        scene.draw_text_layout(&layout, t, peniko::Color::BLACK, TextRendering::COVERAGE);
        let b = built(&scene, 400, 400);
        //Assert
        let fills = b.ops.iter().filter(|o| matches!(o, Op::Fill { .. })).count();
        let glyphs = b.ops.iter().filter(|o| matches!(o, Op::Glyphs { .. })).count();
        if falls_back {
            assert_eq!((glyphs, b.stats.coverage_fallbacks), (0, 1), "{what}: drawn as outlines");
            assert!(fills >= 1, "{what}: outline fills");
        } else {
            assert_eq!((glyphs, fills, b.stats.coverage_fallbacks), (1, 0, 0), "{what}: coverage text");
        }
    }
}

#[test]
fn gradients_paint_looks_and_masks_are_recorded_as_outlines() {
    let Some(fonts) = roboto() else { return };
    // A gradient fill.
    let fill = crate::fills::LinearGradientFill::new(crate::PointF::new(0.0, 0.0), crate::PointF::new(100.0, 0.0), &[crate::fills::ColorStop::new(0.0, Color::BLACK).unwrap(), crate::fills::ColorStop::new(1.0, Color::WHITE).unwrap()], crate::fills::GradientSpread::Pad).unwrap();
    let shape = TextShape::with_fill("Hg", 10.0, 50.0, 12.0, &fonts, fill.into(), coverage()).unwrap();
    let mut scene = VectorScene::new();
    shape.encode(&mut scene, Affine::IDENTITY, Color::BLACK, 1.0);
    assert!(!scene.item_kinds().contains('G'), "a gradient-filled line: outlines");
    // Inside a mask (a destination-in group).
    let shape = TextShape::new("Hg", 10.0, 50.0, 12.0, &fonts, coverage()).unwrap();
    let mut scene = VectorScene::new();
    scene.push_layer(BlendMode::new(Mix::Normal, Compose::DestIn), 1.0, Affine::IDENTITY, &Rect::new(0.0, 0.0, 100.0, 100.0));
    shape.encode(&mut scene, Affine::IDENTITY, Color::BLACK, 1.0);
    scene.pop_layer();
    assert_eq!(scene.item_kinds(), "LFFP", "inside a mask: outlines");
    // A session's line look.
    let mut s = DrawingSession::new(DrawingSessionOptions { fonts: Some(fonts.clone()), layer_opacity: 255, ..Default::default() });
    s.add_layer("T", Color::BLACK);
    s.draw_text("Hg", 10.0, 50.0, 12.0, coverage()).unwrap();
    let mut scene = VectorScene::new();
    s.render_with(&mut scene, 400, 400, &SessionRenderOptions { paint: crate::SessionPaint::Flat, ..Default::default() });
    assert!(!scene.item_kinds().contains('G'), "a flat look: outlines");
}

#[test]
fn coverage_text_keeps_the_scenes_order_and_its_clips() {
    let Some(fonts) = roboto() else { return };
    //Arrange: a background, a gridline, a label, a clip with a label inside, a box drawn over.
    let layout = TextLayoutEngine::layout(&fonts, "12.5", 12.0, None, None).unwrap();
    let mut scene = VectorScene::new();
    let white = Brush::Solid(peniko::Color::WHITE);
    scene.fill(Fill::NonZero, Affine::IDENTITY, &white, None, &Rect::new(0.0, 0.0, 300.0, 200.0));
    scene.stroke(&kurbo::Stroke::new(1.0), Affine::IDENTITY, &Brush::Solid(peniko::Color::BLACK), None, &kurbo::Line::new((0.0, 50.0), (300.0, 50.0)));
    scene.draw_text_layout(&layout, Affine::translate((20.0, 60.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    scene.push_clip_layer(Affine::IDENTITY, &kurbo::Circle::new((150.0, 100.0), 30.0));
    scene.draw_text_layout(&layout, Affine::translate((130.0, 90.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    scene.pop_layer();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(peniko::Color::from_rgb8(200, 0, 0)), None, &Rect::new(25.0, 60.0, 40.0, 80.0));
    //Act
    let b = built(&scene, 300, 200);
    //Assert
    assert_eq!(scene.item_kinds(), "FSGCGPF");
    let kinds: Vec<&str> = b.ops.iter().map(|o| match o {
        Op::Fill { .. } => "fill",
        Op::ClipPush { .. } => "clip",
        Op::ClipPop { .. } => "pop",
        Op::Glyphs { .. } => "glyphs",
        _ => "other",
    }).collect();
    assert_eq!(kinds, ["fill", "fill", "glyphs", "clip", "glyphs", "pop", "fill"], "the order of the scene, the clip around the second label");
}

#[test]
fn consecutive_texts_share_one_operation() {
    let Some(fonts) = roboto() else { return };
    let mut scene = VectorScene::new();
    for (i, t) in ["0", "10", "20", "30"].iter().enumerate() {
        let layout = TextLayoutEngine::layout(&fonts, t, 12.0, None, None).unwrap();
        scene.draw_text_layout(&layout, Affine::translate((20.0 + 40.0 * i as f64, 60.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    }
    let b = built(&scene, 300, 200);
    assert_eq!(b.ops.len(), 1, "four tick labels in a row: one operation");
    assert_eq!(b.glyph_draws.len(), 1, "one page: one draw call");
}

#[test]
fn the_automatic_background_is_the_opaque_rectangle_under_the_text() {
    let Some(fonts) = roboto() else { return };
    let layout = TextLayoutEngine::layout(&fonts, "Legend", 12.0, None, None).unwrap();
    let run = |scene: &mut VectorScene, x: f64| scene.draw_text_layout(&layout, Affine::translate((x, 60.0)), peniko::Color::BLACK, TextRendering::COVERAGE);
    let backs = |scene: &VectorScene| -> Vec<[u8; 3]> { built(scene, 400, 200).glyph_instances.iter().map(|g| encoded([g.back[0], g.back[1], g.back[2]])).collect() };
    // On a blue box: corrected for the box.
    let blue = peniko::Color::from_rgb8(51, 102, 204);
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(blue), None, &Rect::new(10.0, 40.0, 200.0, 90.0));
    run(&mut scene, 20.0);
    assert!(!backs(&scene).is_empty() && backs(&scene).iter().all(|b| *b == [51, 102, 204]), "{:?}", backs(&scene)[0]);
    // Half off the box: the tint's background (white for black text).
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(blue), None, &Rect::new(10.0, 40.0, 40.0, 90.0));
    run(&mut scene, 20.0);
    assert!(backs(&scene).iter().all(|b| *b == [255; 3]));
    // A translucent box, or one inside a round clip, does not count.
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(blue.with_alpha(0.5)), None, &Rect::new(10.0, 40.0, 200.0, 90.0));
    run(&mut scene, 20.0);
    assert!(backs(&scene).iter().all(|b| *b == [255; 3]));
    let mut scene = VectorScene::new();
    scene.push_clip_layer(Affine::IDENTITY, &kurbo::Circle::new((100.0, 60.0), 300.0));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(blue), None, &Rect::new(10.0, 40.0, 200.0, 90.0));
    scene.pop_layer();
    run(&mut scene, 20.0);
    assert!(backs(&scene).iter().all(|b| *b == [255; 3]));
    // A colour given: that colour.
    let mut scene = VectorScene::new();
    scene.draw_text_layout(&layout, Affine::translate((20.0, 60.0)), peniko::Color::BLACK, TextRendering::Coverage(CoverageBackground::Color(Color::from_rgb(255, 0, 0))));
    assert!(backs(&scene).iter().all(|b| *b == [255, 0, 0]));
}

#[test]
fn a_session_override_draws_every_text_as_coverage_or_as_outlines() {
    let Some(fonts) = roboto() else { return };
    let mut s = DrawingSession::new(DrawingSessionOptions { fonts: Some(fonts.clone()), layer_opacity: 255, ..Default::default() });
    s.add_layer("T", Color::BLACK);
    s.draw_text("Hg", 10.0, 50.0, 12.0, TextShapeOptions::default()).unwrap();
    s.draw_text("Hg", 10.0, 80.0, 12.0, coverage()).unwrap();
    let kinds = |options: &SessionRenderOptions| {
        let mut scene = VectorScene::new();
        s.render_with(&mut scene, 400, 400, options);
        scene.item_kinds().replace(['L', 'P'], "")
    };
    assert_eq!(kinds(&SessionRenderOptions::default()), "FFG", "each text's own choice");
    assert_eq!(kinds(&SessionRenderOptions { text_rendering: Some(TextRendering::COVERAGE), ..Default::default() }), "GG");
    assert_eq!(kinds(&SessionRenderOptions { text_rendering: Some(TextRendering::Outlines), ..Default::default() }), "FFFF");
}

#[test]
fn the_default_records_and_builds_exactly_what_it_did_before() {
    let Some(fonts) = roboto() else { return };
    //Arrange: a line with the default options and one with outlines asked for by name.
    let default = TextShape::new("Axis 12.5", 10.0, 50.0, 12.0, &fonts, TextShapeOptions { color: Some(Color::BLACK), ..Default::default() }).unwrap();
    let named = TextShape::new("Axis 12.5", 10.0, 50.0, 12.0, &fonts, TextShapeOptions { color: Some(Color::BLACK), rendering: TextRendering::Outlines, ..Default::default() }).unwrap();
    let mut a = VectorScene::new();
    let mut c = VectorScene::new();
    //Act
    default.encode(&mut a, Affine::scale(1.5), Color::BLACK, 1.0);
    named.encode(&mut c, Affine::scale(1.5), Color::BLACK, 1.0);
    let (ba, bc) = (built(&a, 400, 200), built(&c, 400, 200));
    //Assert
    assert_eq!(TextShapeOptions::default().rendering, TextRendering::Outlines);
    assert_eq!(SessionRenderOptions::default().text_rendering, None);
    assert!(a.item_kinds().chars().all(|k| k == 'F'), "glyph outlines only: {}", a.item_kinds());
    assert!(a.glyphs.is_empty() && a.faces.is_empty());
    assert_eq!(ba.ops, bc.ops);
    assert_eq!(ba.stencil, bc.stencil);
    assert_eq!(ba.cover, bc.cover);
    assert!(ba.glyph_instances.is_empty() && ba.glyph_draws.is_empty() && ba.glyph_pages.pages.is_empty(), "no atlas, nothing rasterised");
    assert_eq!((ba.stats.coverage_glyphs, ba.stats.coverage_fallbacks, ba.stats.glyphs_rasterized, ba.stats.glyph_atlas_pages), (0, 0, 0, 0));
}

#[test]
fn a_still_scene_rasterises_nothing_after_its_first_frame_and_a_new_font_never_meets_old_glyphs() {
    let Some(fonts) = roboto() else { return };
    let session = label_session(&fonts, 100.0, 200.0, 12.0);
    let mut b = Builder::default();
    let mut scene = VectorScene::new();
    session.render(&mut scene, 1280, 720);
    b.build(&scene, 1280, 720);
    let first = b.stats.glyphs_rasterized;
    b.build(&scene, 1280, 720);
    assert!(first > 0);
    assert_eq!(b.stats.glyphs_rasterized, 0, "a still scene: nothing rasterised");
    // The same bytes registered again are a new face: its glyphs are its own.
    let again = roboto().unwrap();
    let mut scene = VectorScene::new();
    label_session(&again, 100.0, 200.0, 12.0).render(&mut scene, 1280, 720);
    b.build(&scene, 1280, 720);
    assert_eq!(b.stats.glyphs_rasterized, first, "keyed by the face's own number");
}
