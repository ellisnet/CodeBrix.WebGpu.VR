//! GPU proof of the whole crate through its one drawing path: the browser crate's own demo scenes
//! (72 of them: every feature of the drawing session - shapes, fills, strokes, paths, text, text
//! blocks, keyframes, camera, timelines, playback, images, sprites, effects, masks, frame
//! operations, transitions, noise, particles, captions, formations, trains, staggers, SVG,
//! Lottie, brush strokes, painting plans, ownership maps, water, safe areas, the debug overlay)
//! rendered by `OffscreenRenderer` into a 1280 x 720 `Rgba8UnormSrgb` texture on this machine's
//! Vulkan adapter, at three times of each scene, read back and written as PNGs; the scenes'
//! own sample points (the browser sample's "check the sample points": drawn, empty, translucent,
//! differs, ink in a box) checked against the pixels; contact sheets of all scenes; and the GPU
//! cost of a redraw of representative scenes at 1024 x 1024 and 2048 x 2048.
//!
//! `CODEBRIX_HMD_DEMO_SCENES=name,name` limits the run to those scenes; `CODEBRIX_HMD_DEMO_COSTS=1`
//! measures the costs (off by default: it takes a while). See tests/support for where the images
//! go and which fonts are used.

// The demo material is a whole sample's catalogue (read-outs, legends, controls for a page); these
// proofs use the scenes and their checks only.
#[allow(dead_code)]
mod demo;
mod support;

use codebrix_hmd_animation::images::ImageSource;
use codebrix_hmd_animation::rendering::{CanvasCalibration, VectorScene};
use demo::{Expect, Settings, FRAME_HEIGHT, FRAME_WIDTH, REGISTRATIONS};
use support::{contact_sheet, demo_fonts, fixture, proof, write_png};

/// A 256 x 256 picture made in code (a sunset over hills with a sun disc), standing in for the
/// picture the browser sample's backend decoded and sent: in the VR library pictures are always
/// decoded by the managed side and handed over as pixels.
fn picture() -> ImageSource {
    let (w, h) = (256u32, 256u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let hill = 0.62 + 0.08 * (fx * 9.0).sin() + 0.04 * (fx * 23.0).cos();
            let sun = ((fx - 0.68).powi(2) + (fy - 0.35).powi(2)).sqrt() < 0.11;
            let c = if fy > hill {
                [40 + (fy * 60.0) as u8, 110 - (fy * 40.0) as u8, 50, 255]
            } else if sun {
                [255, 220, 120, 255]
            } else {
                [(250.0 - fy * 120.0) as u8, (120.0 + fy * 60.0) as u8, (90.0 + fy * 140.0) as u8, 255]
            };
            rgba.extend_from_slice(&c);
        }
    }
    ImageSource::from_rgba(&rgba, w, h).unwrap()
}

/// A 96 x 96 badge (a gold ring with a dark centre and a transparent outside), standing in for
/// the Lottie image layer's picture.
fn badge() -> ImageSource {
    let mut rgba = Vec::with_capacity(96 * 96 * 4);
    for y in 0..96 {
        for x in 0..96 {
            let d = (((x as f32 - 47.5).powi(2) + (y as f32 - 47.5).powi(2)) as f32).sqrt();
            let c = if d > 46.0 { [0, 0, 0, 0] } else if d > 34.0 { [235, 180, 60, 255] } else { [40, 30, 70, 255] };
            rgba.extend_from_slice(&c);
        }
    }
    ImageSource::from_rgba(&rgba, 96, 96).unwrap()
}

/// Hands the scenes their resources (what the browser sample's page fetched from its backend).
fn load_resources(font_bytes: &[Vec<u8>]) {
    for f in font_bytes {
        demo::svg_files::set_svg_font(f.clone());
    }
    for (name, file) in [("gear-train", "gear-train.svg"), ("clock", "clock.svg"), ("smil-scene", "smil-scene.svg"), ("css-scene", "css-scene.svg"), ("features", "features.svg")] {
        demo::svg_files::keep_document(name, String::from_utf8(fixture(file)).unwrap());
    }
    for name in ["A_many_shapes.json", "B_painterly.json", "C_busy_scene.json", "D_features.json", "E_image_layer.json"] {
        demo::lottie_files::set_backend_lottie(name, &fixture(name)).unwrap();
    }
    demo::captions::set_backend_captions(String::from_utf8(fixture("caption-scene.srt")).unwrap());
    demo::pictures::set_backend_picture(picture());
    demo::pictures::set_backend_png_picture(picture());
    demo::pictures::set_backend_jpeg_picture(picture());
    demo::lottie_images::set_backend_badge(badge());
}

/// The scenes this run renders (all, or those named by CODEBRIX_HMD_DEMO_SCENES).
fn chosen() -> Vec<usize> {
    let only: Option<Vec<String>> = std::env::var("CODEBRIX_HMD_DEMO_SCENES").ok().filter(|s| !s.is_empty()).map(|s| s.split(',').map(|n| n.trim().to_string()).collect());
    (0..REGISTRATIONS.len()).filter(|&i| only.as_ref().is_none_or(|o| o.iter().any(|n| n == REGISTRATIONS[i].0))).collect()
}

/// The scene's sample points judged against straight RGBA pixels of the frame (the browser
/// sample's rules, page.rs): (passed, failed descriptions).
fn judge(points: &[demo::SamplePoint], pixels: &[u8], w: u32, h: u32) -> (usize, Vec<String>) {
    let rect = CanvasCalibration::get_drawing_rect(w as f32, h as f32, (FRAME_WIDTH, FRAME_HEIGHT));
    let scale = rect.width / FRAME_WIDTH as f32;
    let read = |x: f32, y: f32| {
        let px = ((rect.x + x * scale) as u32).min(w - 1);
        let py = ((rect.y + y * scale) as u32).min(h - 1);
        let k = ((py * w + px) * 4) as usize;
        [pixels[k], pixels[k + 1], pixels[k + 2], pixels[k + 3]]
    };
    let values: Vec<[u8; 4]> = points.iter().map(|p| read(p.x, p.y)).collect();
    let max_alpha = |x: f32, y: f32, bw: f32, bh: f32| {
        let (x0, y0) = (((rect.x + x * scale) as u32).min(w - 1), ((rect.y + y * scale) as u32).min(h - 1));
        let (x1, y1) = (((rect.x + (x + bw) * scale) as u32).min(w - 1), ((rect.y + (y + bh) * scale) as u32).min(h - 1));
        let mut most = 0u8;
        for py in y0..=y1 {
            for px in x0..=x1 {
                most = most.max(pixels[((py * w + px) * 4 + 3) as usize]);
            }
        }
        most
    };
    let mut passed = 0;
    let mut failed = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let v = values[i];
        let ok = match p.expect {
            Expect::Drawn => v[3] > 200,
            Expect::Empty => v[3] < 30,
            Expect::Translucent => v[3] > 100 && v[3] < 160,
            Expect::Differs(j) => (0..4).any(|c| (v[c] as i32 - values[j][c] as i32).abs() > 12),
            Expect::InkInBox(bw, bh) => max_alpha(p.x, p.y, bw, bh) > 200,
            Expect::NoInkInBox(bw, bh) => max_alpha(p.x, p.y, bw, bh) < 30,
        };
        if ok {
            passed += 1;
        } else {
            failed.push(format!("{} at ({}, {}) expected {:?}, read {:?}", p.name, p.x, p.y, p.expect, v));
        }
    }
    (passed, failed)
}

#[test]
fn the_demo_scenes_render_into_a_texture_at_several_times() {
    let Some(mut proof) = proof() else { return };
    let (fonts, font_bytes, font_name) = demo_fonts();
    eprintln!("fonts: {font_name}");
    load_resources(&font_bytes);
    let (w, h) = (FRAME_WIDTH, FRAME_HEIGHT);
    let mut sheet = Vec::new();
    let mut sheet_number = 1;
    let mut summary = Vec::new();
    let mut failures = Vec::new();
    let indices = chosen();
    for (n, &i) in indices.iter().enumerate() {
        let (name, create) = REGISTRATIONS[i];
        let mut scene = create(&fonts);
        scene.apply_settings(&Settings::from_controls(scene.controls()));
        let duration = scene.duration_seconds();
        let mut frame = VectorScene::new();
        let mut middle = None;
        for (k, fraction) in [0.2, 0.55, 0.9].into_iter().enumerate() {
            let t = duration * fraction;
            frame.reset();
            scene.render(t, &mut frame, w, h);
            let pixels = proof.capture(&frame, w, h, [0.0; 4]);
            let points = scene.checks();
            let own = scene.pixel_check().map(|check| check(&pixels, w, h));
            let (passed, failed) = judge(&points, &pixels, w, h);
            let opaque = support::over(&pixels, [18, 20, 30]);
            write_png(&format!("demo-{name}-{k}-t{t:.2}s.png"), w, h, &opaque);
            summary.push(format!("{name}\t{t:.2}\tpoints {passed}/{}\t{}", points.len(), own.clone().unwrap_or_default()));
            for f in failed {
                // The missing-characters scene's points check the FONTS' own .notdef glyphs
                // (Roboto's is a box, Open Sans's has no ink): with Doto standing in for both
                // they measure Doto, not the renderer, and are reported without failing.
                if name == "missing-characters" && font_name.starts_with("Doto") {
                    summary.push(format!("NOT CHECKED without the real fonts: {name} at {t:.2} s: {f}"));
                } else {
                    failures.push(format!("{name} at {t:.2} s: {f}"));
                }
            }
            if k == 1 {
                middle = Some(opaque);
            }
        }
        sheet.push((w, h, middle.unwrap()));
        if sheet.len() == 6 || n + 1 == indices.len() {
            let (sw, sh, rgba) = contact_sheet(&sheet, 2, 2);
            write_png(&format!("demo-sheet-{sheet_number:02}.png"), sw, sh, &rgba);
            sheet.clear();
            sheet_number += 1;
        }
    }
    let report = format!("fonts: {font_name}\n{}\nSAMPLE POINTS NOT MET:\n{}\n", summary.join("\n"), failures.join("\n"));
    std::fs::write(support::proof_dir().join("demo-sample-points.txt"), &report).unwrap();
    eprintln!("{report}");
    assert!(failures.is_empty(), "{} sample points not met (see demo-sample-points.txt)", failures.len());
}
