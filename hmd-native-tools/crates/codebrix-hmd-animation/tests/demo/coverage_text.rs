//! "coverage-text" (no C# scene; the crate's coverage text): the same small text drawn as glyph
//! OUTLINES (left half of each panel) and as COVERAGE TEXT (right half) at 10, 12 and 14 px over
//! white, over a dark background and over a mid colour; heavier lines at 24 px in a colour at four
//! alphas; a label turned a quarter turn (through the VectorScene door); a label with a box drawn
//! over it (draw order); a label cut by a clip. Still: nothing moves, so a still frame rasterises
//! nothing (the read-outs). Its pixel check (on "Check the sample points") reads the layer's own
//! pixels: the coverage rows' baselines on a whole device pixel (the row under the ink is the
//! panel's colour exactly), the 24 px lines' fully covered pixels equal to the browser's sRGB blend
//! of the colour at its alpha, every partly covered pixel of a coloured row on the browser's blend
//! line of the text and panel colours, the box over the text exactly its colour, nothing of the
//! clipped label past the clip, and ink in the turned label. Below them, on the white and the dark
//! panel: a label in a filled box with its own outline, and a label crossed by thin gridlines -
//! both drawn after the lines and outlines that cross them; their partly covered pixels (away from
//! the lines) lie on the browser's blend line of the text and the fill that holds them.

use codebrix_hmd_animation::kurbo::{Affine, Rect};
use codebrix_hmd_animation::rendering::{CanvasCalibration, RenderStats, VectorScene};
use codebrix_hmd_animation::shapes::{LineShape, LineShapeOptions, RectangleShape, RectangleShapeOptions, TextShape, TextShapeOptions};
use codebrix_hmd_animation::text::{FontRegistry, TextLayoutEngine, TextRendering};
use codebrix_hmd_animation::{Color, DrawingSession};

use crate::demo::{create_frame_session, DemoScene, PixelCheck, Readout, DIM, FRAME_HEIGHT, FRAME_WIDTH};

const TITLE: &str = "Coverage text";
const DESCRIPTION: &str = "TextRendering::COVERAGE: glyph masks on whole device pixels with a browser's edge weight (right half of each panel) beside outlines (left half)";
/// The panels' left edges, their width, top and bottom (frame units).
const PANELS: [f32; 3] = [32.0, 440.0, 848.0];
const PANEL_WIDTH: f32 = 400.0;
const PANEL_TOP: f32 = 104.0;
const PANEL_BOTTOM: f32 = 700.0;
/// Each panel's colour and the text colours drawn on it: the checked colour and the colour of the
/// rows for the eye.
const BACKS: [Color; 3] = [Color::from_rgb(255, 255, 255), Color::from_rgb(24, 26, 36), Color::from_rgb(128, 150, 180)];
const CHECKED: [Color; 3] = [Color::from_rgb(20, 40, 140), Color::from_rgb(250, 220, 120), Color::from_rgb(90, 10, 20)];
const EYE: [Color; 3] = [Color::from_rgb(0, 0, 0), Color::from_rgb(236, 236, 244), Color::from_rgb(0, 0, 0)];
/// The checked rows: flat-bottomed glyphs only, so nothing is below the baseline. Baselines a
/// fraction of a pixel off the grid (the outlines show it; coverage text snaps).
const CHECKED_TEXT: &str = "HILT 1247 EFZ";
const SIZES: [f32; 3] = [10.0, 12.0, 14.0];
const CHECKED_BASELINES: [f32; 3] = [140.4, 172.4, 206.4];
/// The rows for the eye.
const EYE_TEXT: [&str; 3] = ["Temperature 21.5 \u{b0}C (axis)", "Pressure 1013 hPa, y = 0.25", "Legend: Series 1, Series 2"];
const EYE_BASELINES: [f32; 3] = [252.4, 284.4, 318.4];
/// The 24 px lines, one per alpha.
const HEAVY_ALPHAS: [u8; 4] = [255, 192, 128, 64];
const HEAVY_BASELINE: f32 = 380.4;
const HEAVY_SIZE: f32 = 24.0;
/// The order label (white panel) and the box drawn over it; the clipped label (mid panel) and
/// the clip's right edge; the turned label (dark panel).
const ORDER_BASELINE: f32 = 450.4;
const ORDER_BOX: (f32, f32, f32, f32) = (300.0, 430.0, 350.0, 456.0);
const CLIP_BASELINE: f32 = 450.4;
const CLIP_RIGHT: f32 = 1100.0;
const TURNED_AT: (f32, f32) = (800.0, 640.0);
const COLUMN: f32 = 204.0;
/// The boxed label (white and dark panels): the box (x offset in the panel, top, width, height),
/// its fill and outline colours per panel, and the label's baseline.
const BOX: (f32, f32, f32, f32) = (12.0, 500.0, 300.0, 40.0);
const BOX_FILLS: [Color; 2] = [Color::from_rgb(255, 250, 220), Color::from_rgb(40, 44, 60)];
const BOX_OUTLINES: [Color; 2] = [Color::from_rgb(60, 60, 60), Color::from_rgb(150, 150, 150)];
const BOX_BASELINE: f32 = 526.4;
/// The crossed label: the gridlines' colour per panel, their horizontal line's y, the vertical
/// lines' x offsets in the panel, and the label's baseline.
const GRID_COLORS: [Color; 2] = [Color::from_rgb(200, 200, 200), Color::from_rgb(70, 70, 80)];
const GRID_Y: f32 = 582.0;
const GRID_XS: [f32; 6] = [30.0, 60.0, 90.0, 120.0, 150.0, 180.0];
const GRID_BASELINE: f32 = 588.4;
const CROSSED_TEXT: &str = "Crossed HILT 1247 EFZ";

pub struct CoverageTextScene {
    session: DrawingSession,
    fonts: FontRegistry,
    stats: RenderStats,
    stills: u64,
}

fn text(fonts: &FontRegistry, s: &str, x: f32, y: f32, size: f32, color: Color, coverage: bool) -> TextShape {
    let rendering = if coverage { TextRendering::COVERAGE } else { TextRendering::Outlines };
    TextShape::new(s, x, y, size, fonts, TextShapeOptions { color: Some(color), rendering, ..TextShapeOptions::default() }).unwrap()
}

impl CoverageTextScene {
    pub fn new(fonts: &FontRegistry) -> CoverageTextScene {
        let mut session = create_frame_session(fonts, TITLE, DESCRIPTION);
        let layer = session.add_layer("Panels", DIM);
        for (i, x0) in PANELS.iter().enumerate() {
            layer.add_shape(RectangleShape::new(*x0, PANEL_TOP, PANEL_WIDTH, PANEL_BOTTOM - PANEL_TOP, RectangleShapeOptions { stroke_thickness: 1.0, color: Some(BACKS[i]), is_filled: true, ..Default::default() }).unwrap());
            for coverage in [false, true] {
                let x = x0 + 12.0 + if coverage { COLUMN } else { 0.0 };
                for (k, size) in SIZES.iter().enumerate() {
                    layer.add_shape(text(fonts, CHECKED_TEXT, x, CHECKED_BASELINES[k], *size, CHECKED[i], coverage));
                    layer.add_shape(text(fonts, EYE_TEXT[k], x, EYE_BASELINES[k], *size, EYE[i], coverage));
                }
            }
            for (j, alpha) in HEAVY_ALPHAS.iter().enumerate() {
                let c = CHECKED[i];
                layer.add_shape(text(fonts, "HIL", x0 + 12.0 + j as f32 * 96.0, HEAVY_BASELINE, HEAVY_SIZE, Color::from_rgba(c.r, c.g, c.b, *alpha), true));
            }
        }
        // A label in a filled box with its own outline, and a label crossed by gridlines (white and
        // dark panels): the fill under each holds the label; the outline and the lines only cross it.
        for i in 0..2 {
            let x0 = PANELS[i];
            let (bx, by, bw, bh) = BOX;
            layer.add_shape(RectangleShape::new(x0 + bx, by, bw, bh, RectangleShapeOptions { stroke_thickness: 1.0, color: Some(BOX_FILLS[i]), is_filled: true, ..Default::default() }).unwrap());
            layer.add_shape(RectangleShape::new(x0 + bx, by, bw, bh, RectangleShapeOptions { stroke_thickness: 1.0, color: Some(BOX_OUTLINES[i]), is_filled: false, ..Default::default() }).unwrap());
            layer.add_shape(text(fonts, "Boxed HILT 1247 EFZ", x0 + bx + 10.0, BOX_BASELINE, 14.0, CHECKED[i], true));
            let line = |x1: f32, y1: f32, x2: f32, y2: f32| LineShape::new(x1, y1, x2, y2, LineShapeOptions { stroke_thickness: 1.0, color: Some(GRID_COLORS[i]) }).unwrap();
            layer.add_shape(line(x0 + 12.0, GRID_Y, x0 + 312.0, GRID_Y));
            for gx in GRID_XS {
                layer.add_shape(line(x0 + gx, GRID_Y - 20.0, x0 + gx, GRID_Y + 12.0));
            }
            layer.add_shape(text(fonts, CROSSED_TEXT, x0 + 22.0, GRID_BASELINE, 14.0, CHECKED[i], true));
        }
        // Draw order: a box over the label on the white panel, drawn after it.
        layer.add_shape(text(fonts, "ORDER HILT", PANELS[0] + 12.0 + COLUMN, ORDER_BASELINE, 14.0, CHECKED[0], true));
        let (bx0, by0, bx1, by1) = ORDER_BOX;
        layer.add_shape(RectangleShape::new(bx0, by0, bx1 - bx0, by1 - by0, RectangleShapeOptions { stroke_thickness: 1.0, color: Some(Color::from_rgb(0, 160, 0)), is_filled: true, ..Default::default() }).unwrap());
        CoverageTextScene { session, fonts: fonts.clone(), stats: RenderStats::default(), stills: 0 }
    }
}

impl DemoScene for CoverageTextScene {
    fn name(&self) -> &'static str {
        "coverage-text"
    }

    fn title(&self) -> &'static str {
        TITLE
    }

    fn description(&self) -> &'static str {
        DESCRIPTION
    }

    fn render(&mut self, seconds: f64, scene: &mut VectorScene, width: u32, height: u32) {
        self.session.set_time(seconds);
        self.session.render_with_background(scene, width, height);
        // Through the door, in the frame's units under the calibration: a clipped label and a
        // label turned a quarter turn (counter-clockwise, as a plot's y-axis title).
        let frame = self.session.calibration_transform(width, height);
        let ink = |c: Color| codebrix_hmd_animation::peniko::Color::from_rgba8(c.r, c.g, c.b, c.a);
        if let Ok(layout) = TextLayoutEngine::layout(&self.fonts, "CLIPPED HILT 1247", 14.0, None, None) {
            let baseline = layout.lines().first().map_or(0.0, |l| l.baseline()) as f64;
            scene.push_clip_layer(frame, &Rect::new(PANELS[2] as f64, PANEL_TOP as f64, CLIP_RIGHT as f64, PANEL_BOTTOM as f64));
            scene.draw_text_layout(&layout, frame * Affine::translate(((PANELS[2] + 12.0 + COLUMN) as f64 - 60.0, CLIP_BASELINE as f64 - baseline)), ink(CHECKED[2]), TextRendering::COVERAGE);
            scene.pop_layer();
        }
        if let Ok(layout) = TextLayoutEngine::layout(&self.fonts, "Turned axis title", 14.0, None, None) {
            let turned = frame * Affine::translate((TURNED_AT.0 as f64, TURNED_AT.1 as f64)) * Affine::rotate(-std::f64::consts::FRAC_PI_2);
            scene.draw_text_layout(&layout, turned, ink(CHECKED[1]), TextRendering::COVERAGE);
        }
    }

    fn see_stats(&mut self, stats: &RenderStats) {
        if stats.glyphs_rasterized == 0 && stats.coverage_glyphs > 0 {
            self.stills += 1;
        } else {
            self.stills = 0;
        }
        self.stats = *stats;
    }

    fn readouts(&self) -> Vec<Readout> {
        let s = &self.stats;
        vec![
            Readout::new("glyphs", "Coverage glyphs drawn / runs drawn as outlines instead", format!("{} / {}", s.coverage_glyphs, s.coverage_fallbacks)),
            Readout::new("rasterized", "Glyphs rasterised in the last frame", s.glyphs_rasterized),
            Readout::new("still-frames", "Frames in a row that rasterised nothing", self.stills),
            Readout::new("atlas", "Atlas pages / bytes", format!("{} / {}", s.glyph_atlas_pages, s.glyph_atlas_bytes)),
            Readout::new("uploads", "Atlas bytes uploaded in the last frame", s.glyph_upload_bytes),
        ]
    }

    fn pixel_check(&self) -> Option<PixelCheck> {
        Some(Box::new(check))
    }
}

/// The browser's sRGB-value blend of a colour at coverage `a` over a background, 0..255.
fn browser(c: Color, b: Color, a: f32) -> [f32; 3] {
    [(c.r, b.r), (c.g, b.g), (c.b, b.b)].map(|(c, b)| c as f32 * a + b as f32 * (1.0 - a))
}

/// The linear-light blend (what outlines get), 0..255, for the report.
fn linear(c: Color, b: Color, a: f32) -> [f32; 3] {
    let dec = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let enc = |v: f32| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    [(c.r, b.r), (c.g, b.g), (c.b, b.b)].map(|(c, b)| enc(dec(c) * a + dec(b) * (1.0 - a)) * 255.0)
}

/// The scene's pixel check (see the module's text).
fn check(pixels: &[u8], w: u32, h: u32) -> String {
    let rect = CanvasCalibration::get_drawing_rect(w as f32, h as f32, (FRAME_WIDTH, FRAME_HEIGHT));
    let scale = rect.width / FRAME_WIDTH as f32;
    let dev = |x: f32, y: f32| (((rect.x + x * scale).round() as i64).clamp(0, w as i64 - 1), ((rect.y + y * scale).round() as i64).clamp(0, h as i64 - 1));
    let px = |x: i64, y: i64| -> [u8; 4] {
        let k = ((y as usize) * w as usize + x as usize) * 4;
        [pixels[k], pixels[k + 1], pixels[k + 2], pixels[k + 3]]
    };
    let dist = |p: [u8; 4], c: Color| (p[0] as i32 - c.r as i32).abs().max((p[1] as i32 - c.g as i32).abs()).max((p[2] as i32 - c.b as i32).abs());
    let mut lines: Vec<String> = Vec::new();
    let mut infos: Vec<String> = Vec::new();
    let mut failed = 0;
    let mut points = 0;
    let mut report = |ok: bool, line: String| {
        points += 1;
        if !ok {
            failed += 1;
        }
        lines.push(format!("{} {}", if ok { "PASS" } else { "FAIL" }, line));
    };
    for i in 0..3 {
        let (b, c) = (BACKS[i], CHECKED[i]);
        let x0 = PANELS[i] + 12.0;
        for (k, size) in SIZES.iter().enumerate() {
            for coverage in [true, false] {
                // The row's box: from a size above the baseline to 4 units below.
                let left = x0 + if coverage { COLUMN } else { 0.0 };
                let (ax, ay) = dev(left - 2.0, CHECKED_BASELINES[k] - size);
                let (bx, by) = dev((left + COLUMN - 16.0).min(PANELS[i] + PANEL_WIDTH - 2.0), CHECKED_BASELINES[k] + 4.0);
                // The lowest row with a fully covered pixel (the text's colour), and the row under it.
                let full = (ay..by).rev().find(|y| (ax..bx).any(|x| dist(px(x, *y), c) <= 3));
                let Some(full) = full else {
                    report(!coverage, format!("panel {i} size {size} {}: no fully covered pixel found", if coverage { "coverage" } else { "outlines" }));
                    continue;
                };
                let differing: Vec<(i64, [u8; 4])> = (ax..bx).filter(|x| dist(px(*x, full + 1), b) > 1).map(|x| (x, px(x, full + 1))).collect();
                let under = differing.len();
                if coverage {
                    report(under == 0, format!("panel {i} size {size} coverage: the row under the ink (device row {}) is the panel's colour ({under} pixels differ{})", full + 1, if under > 0 { format!(": {:?}", &differing[..under.min(6)]) } else { String::new() }));
                    // Every partly covered pixel on the browser's blend line between panel and text.
                    let mut worst = 0.0f32;
                    let mut worst_linear = 0.0f32;
                    let mut partial = 0;
                    for y in ay..by {
                        for x in ax..bx {
                            let p = px(x, y);
                            let channels: Vec<usize> = (0..3).filter(|ch| ([c.r, c.g, c.b][*ch] as i32 - [b.r, b.g, b.b][*ch] as i32).abs() >= 60).collect();
                            let a: f32 = channels.iter().map(|ch| (p[*ch] as f32 - [b.r, b.g, b.b][*ch] as f32) / ([c.r, c.g, c.b][*ch] as f32 - [b.r, b.g, b.b][*ch] as f32)).sum::<f32>() / channels.len() as f32;
                            if !(0.1..=0.9).contains(&a) {
                                continue;
                            }
                            partial += 1;
                            let expected = browser(c, b, a);
                            let off = (0..3).map(|ch| (p[ch] as f32 - expected[ch]).abs()).fold(0.0, f32::max);
                            worst = worst.max(off);
                            // The best linear-light coverage for the same pixel, for comparison.
                            let best_linear = (0..=100).map(|t| t as f32 / 100.0).map(|t| (0..3).map(|ch| (p[ch] as f32 - linear(c, b, t)[ch]).abs()).fold(0.0, f32::max)).fold(f32::MAX, f32::min);
                            worst_linear = worst_linear.max(best_linear);
                        }
                    }
                    report(partial > 0 && worst <= 4.0, format!("panel {i} size {size} coverage: {partial} partly covered pixels on the browser's blend line within {worst:.1} / 255 (the best linear-light blend misses by up to {worst_linear:.1})"));
                } else {
                    infos.push(format!("INFO panel {i} size {size} outlines: {under} pixels of the row under the ink differ from the panel (the baseline off the grid)"));
                }
            }
        }
        // The 24 px lines: a fully covered pixel is the colour at its alpha, as a browser blends it.
        for (j, alpha) in HEAVY_ALPHAS.iter().enumerate() {
            let a = *alpha as f32 / 255.0;
            let left = x0 + j as f32 * 96.0;
            let (ax, ay) = dev(left, HEAVY_BASELINE - HEAVY_SIZE);
            let (bx, by) = dev(left + 60.0, HEAVY_BASELINE);
            let mut farthest = [b.r, b.g, b.b, 255];
            for y in ay..by {
                for x in ax..bx {
                    let p = px(x, y);
                    if dist(p, b) > dist(farthest, b) {
                        farthest = p;
                    }
                }
            }
            let expected = browser(c, b, a);
            let lin = linear(c, b, a);
            let off = (0..3).map(|ch| (farthest[ch] as f32 - expected[ch]).abs()).fold(0.0, f32::max);
            report(off <= 3.0, format!("panel {i} alpha {alpha}: the inkiest pixel {:?} against the browser's blend {:?} (off {off:.1}; linear light would be {:?})", &farthest[..3], expected.map(|v| v.round() as i32), lin.map(|v| v.round() as i32)));
        }
    }
    // The boxed and the crossed labels: partly covered pixels away from the outline and the lines
    // on the browser's blend line of the text and the fill holding it (the box, the panel).
    for i in 0..2 {
        let c = CHECKED[i];
        let x0 = PANELS[i];
        let (bx, by, bw, bh) = BOX;
        let near = |v: f32, at: f32| (v - at).abs() < 2.5;
        for (name, fill, left, right, top, bottom, lines) in [
            ("boxed", BOX_FILLS[i], x0 + bx + 3.0, x0 + bx + bw - 3.0, by + 3.0, by + bh - 3.0, false),
            ("crossed", BACKS[i], x0 + 18.0, x0 + 330.0, GRID_BASELINE - 16.0, GRID_BASELINE + 5.0, true),
        ] {
            let (ax, ay) = dev(left, top);
            let (bx1, by1) = dev(right, bottom);
            let channels: Vec<usize> = (0..3).filter(|ch| ([c.r, c.g, c.b][*ch] as i32 - [fill.r, fill.g, fill.b][*ch] as i32).abs() >= 60).collect();
            let mut worst = 0.0f32;
            let mut partial = 0;
            for y in ay..by1 {
                for x in ax..bx1 {
                    // Frame units of the pixel's centre: away from the crossing lines.
                    let (fx, fy) = ((x as f32 + 0.5 - rect.x) / scale, (y as f32 + 0.5 - rect.y) / scale);
                    if lines && (near(fy, GRID_Y) || GRID_XS.iter().any(|g| near(fx, x0 + g))) {
                        continue;
                    }
                    let p = px(x, y);
                    let a: f32 = channels.iter().map(|ch| (p[*ch] as f32 - [fill.r, fill.g, fill.b][*ch] as f32) / ([c.r, c.g, c.b][*ch] as f32 - [fill.r, fill.g, fill.b][*ch] as f32)).sum::<f32>() / channels.len() as f32;
                    if !(0.1..=0.9).contains(&a) {
                        continue;
                    }
                    partial += 1;
                    let expected = browser(c, fill, a);
                    worst = worst.max((0..3).map(|ch| (p[ch] as f32 - expected[ch]).abs()).fold(0.0, f32::max));
                }
            }
            report(partial > 0 && worst <= 4.0, format!("panel {i} {name}: {partial} partly covered pixels on the browser's blend line of the text and the fill holding it within {worst:.1} / 255"));
        }
    }
    // Draw order: the box drawn after the label covers it, exactly its colour.
    let (bx0, by0, bx1, by1) = ORDER_BOX;
    let (ax, ay) = dev(bx0, by0);
    let (bx, by) = dev(bx1, by1);
    let green = Color::from_rgb(0, 160, 0);
    let off = (ay + 1..by - 1).flat_map(|y| (ax + 1..bx - 1).map(move |x| (x, y))).filter(|(x, y)| dist(px(*x, *y), green) > 1).count();
    report(off == 0, format!("order: the box drawn after the label is its own colour ({off} pixels differ)"));
    // The clip: nothing of the label past its right edge, ink before it.
    let (cx, ay) = dev(CLIP_RIGHT, CLIP_BASELINE - 14.0);
    let (ex, by) = dev(CLIP_RIGHT + 80.0, CLIP_BASELINE + 4.0);
    let past = (ay..by).flat_map(|y| (cx + 1..ex).map(move |x| (x, y))).filter(|(x, y)| dist(px(*x, *y), BACKS[2]) > 1).count();
    let (lx, _) = dev(CLIP_RIGHT - 60.0, 0.0);
    let before = (ay..by).flat_map(|y| (lx..cx - 1).map(move |x| (x, y))).filter(|(x, y)| dist(px(*x, *y), BACKS[2]) > 40).count();
    report(past == 0 && before > 0, format!("clip: {past} pixels drawn past the clip, {before} ink pixels before it"));
    // The turned label: ink.
    let (tx0, ty0) = dev(TURNED_AT.0 - 2.0, TURNED_AT.1 - 140.0);
    let (tx1, ty1) = dev(TURNED_AT.0 + 20.0, TURNED_AT.1 + 2.0);
    let ink = (ty0..ty1).flat_map(|y| (tx0..tx1).map(move |x| (x, y))).filter(|(x, y)| dist(px(*x, *y), BACKS[1]) > 100).count();
    report(ink > 20, format!("turned: {ink} ink pixels in the quarter-turned label"));
    lines.extend(infos);
    format!("points={points} passed={} failed={failed} size={w}x{h}\n{}", points - failed, lines.join("\n"))
}
