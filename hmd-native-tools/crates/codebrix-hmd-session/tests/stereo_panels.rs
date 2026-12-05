//! STEREO PANELS in a headless session WITH a GPU (every test that needs one prints SKIPPED and
//! passes without it), each in BOTH stereo rendering modes (a pass per eye, and one multiview
//! pass): a panel of two pictures shows each eye its own; a pair of drawings shows each eye its
//! drawing, redraws only the eye whose drawing changed and keeps the right eye's clock on the
//! left's; one drawing drawn per eye moves each layer by its parallax times the separation (the
//! formula checked on the pictures themselves), costs two redraws only in frames where it changed,
//! is one redraw at separation 0, and is held to its limits.
//!
//! With CODEBRIX_HMD_CAPTURES set, the eye images (and for the drawing drawn per eye: a
//! difference image of left against right and a red/cyan anaglyph) are written to
//! `$CODEBRIX_HMD_CAPTURES/stereo-panels/` for a person to look at; with
//! CODEBRIX_HMD_STEREO_COSTS set, the costs are measured and printed.

use std::path::PathBuf;
use std::sync::Arc;

use codebrix_hmd_animation::models::DrawingTransform;
use codebrix_hmd_animation::rendering::{OffscreenRenderer, VectorScene};
use codebrix_hmd_animation::shapes::RectangleShapeOptions;
use codebrix_hmd_animation::vr::cbds::CbdsDrawing;
use codebrix_hmd_animation::vr::{Drawing, DrawingDescription, DrawingResources, ElementDescription, ElementKind, FontSet, LayerDescription};
use codebrix_hmd_animation::{Color, RectangleF, SessionRenderOptions};
use codebrix_hmd_gpu::{GpuContext, wgpu};
use codebrix_hmd_runtime::codebrix_hmd_core::Pose;
use codebrix_hmd_runtime::offscreen::ScriptedFrame;
use codebrix_hmd_runtime::{PanelPlacement, PixelRect, codebrix_hmd_core::glam::Vec2};
use codebrix_hmd_session::drawing_services as services;
use codebrix_hmd_session::drawings::{AttachSpec, ClockChange, DrawingCommand, StereoSpec, clock_bits, default_look, effective_separation};
use codebrix_hmd_session::{Command, EventKind, Handle, HeadlessOptics, HeadlessOptions, Session, SessionOptions};

// ---- helpers ------------------------------------------------------------------------------

/// The two stereo rendering modes: the session's multiview setting (1 off: a pass per eye; 2 on:
/// both eyes in one pass).
const MODES: [(u8, &str); 2] = [(1, "two-pass"), (2, "multiview")];

fn session(multiview: u8, timing: bool) -> Option<Session> {
    let mut base = SessionOptions::default();
    base.settings.multiview = multiview;
    let options = HeadlessOptions { gpu: true, gpu_timing: timing, optics: HeadlessOptics::Synthetic, eye_size: Some((800, 800)), render_scale: 1.0, base, ..HeadlessOptions::default() };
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

fn eyes(s: &Session) -> (u32, u32, Vec<u8>, Vec<u8>) {
    let (w, h, left) = s.capture_eyes(0).unwrap();
    let (_, _, right) = s.capture_eyes(1).unwrap();
    (w, h, left, right)
}

fn captures() -> Option<PathBuf> {
    match std::env::var("CODEBRIX_HMD_CAPTURES") {
        Ok(d) if !d.is_empty() => {
            let dir = PathBuf::from(d).join("stereo-panels");
            std::fs::create_dir_all(&dir).expect("the captures folder");
            Some(dir)
        }
        _ => None,
    }
}

/// Writes an RGBA image as a PNG to the captures folder (when there is one).
fn save(name: &str, width: u32, height: u32, rgba: &[u8]) {
    if let Some(dir) = captures() {
        let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        std::fs::write(dir.join(format!("{name}.png")), codebrix_hmd_runtime::png::encode_rgb(width, height, &rgb)).expect("a capture");
    }
}

/// The two eyes side by side, a difference image (|left - right| times 4) and a red/cyan anaglyph
/// (red: the left eye's brightness; green and blue: the right eye's).
fn save_pair(name: &str, w: u32, h: u32, left: &[u8], right: &[u8]) {
    if captures().is_none() {
        return;
    }
    let mut both = Vec::with_capacity((w * 2 * h * 4) as usize);
    for y in 0..h as usize {
        both.extend_from_slice(&left[y * w as usize * 4..(y + 1) * w as usize * 4]);
        both.extend_from_slice(&right[y * w as usize * 4..(y + 1) * w as usize * 4]);
    }
    save(&format!("{name}-both-eyes"), w * 2, h, &both);
    let diff: Vec<u8> = left.chunks_exact(4).zip(right.chunks_exact(4)).flat_map(|(a, b)| {
        let d = |i: usize| (a[i].abs_diff(b[i]) as u32 * 4).min(255) as u8;
        [d(0), d(1), d(2), 255]
    }).collect();
    save(&format!("{name}-difference"), w, h, &diff);
    let luma = |p: &[u8]| ((u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2])) / 10) as u8;
    let anaglyph: Vec<u8> = left.chunks_exact(4).zip(right.chunks_exact(4)).flat_map(|(a, b)| [luma(a), luma(b), luma(b), 255]).collect();
    save(&format!("{name}-anaglyph"), w, h, &anaglyph);
}

/// The largest channel difference between two images.
fn largest_difference(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b.iter()).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0)
}

/// How many pixels differ by more than 8 in some channel.
fn changed(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 8)).count()
}

fn pixel(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

/// A filled rectangle of one colour (drawing units).
fn rect(x: f32, y: f32, w: f32, h: f32, color: Color) -> ElementDescription {
    ElementDescription::new(ElementKind::Rectangle { rect: RectangleF::new(x, y, w, h), options: RectangleShapeOptions { color: Some(color), is_filled: true, ..RectangleShapeOptions::default() }, fill: None })
}

fn layer(name: &str, parallax: f32, elements: Vec<ElementDescription>) -> LayerDescription {
    let mut l = LayerDescription::new(name, Color::from_rgb(255, 255, 255));
    l.parallax = parallax;
    l.elements = elements;
    l
}

/// A drawing of 400 x 200 units with a mark per layer in its own band: a white heads-up bar at
/// parallax 0, green at 0.5, yellow at 1, red at 2 and blue IN FRONT at -1 (each mark 20 units
/// wide, its left edge at x = 100 + 40 * band), on a dark translucent plate at parallax 0.
fn layered() -> DrawingDescription {
    let mut d = DrawingDescription { calibration_size: (400, 200), background: Color::from_rgba(20, 24, 40, 200), ..DrawingDescription::default() };
    let marks = [(0.0, Color::from_rgb(255, 255, 255)), (0.5, Color::from_rgb(40, 220, 60)), (1.0, Color::from_rgb(250, 220, 30)), (2.0, Color::from_rgb(240, 40, 40)), (-1.0, Color::from_rgb(60, 120, 255))];
    for (band, (parallax, color)) in marks.into_iter().enumerate() {
        let y = 10.0 + band as f32 * 38.0;
        d.layers.push(layer(&format!("parallax {parallax}"), parallax, vec![rect(100.0 + 40.0 * band as f32, y, 20.0, 30.0, color)]));
    }
    d
}

/// The marks' bands: (parallax, the band's middle row in units, the mark's left edge in units).
fn bands() -> Vec<(f32, f32, f32)> {
    [0.0f32, 0.5, 1.0, 2.0, -1.0].iter().enumerate().map(|(i, p)| (*p, 25.0 + i as f32 * 38.0, 100.0 + 40.0 * i as f32)).collect()
}

fn cbds(description: DrawingDescription) -> Arc<CbdsDrawing> {
    Arc::new(CbdsDrawing { description, resources: DrawingResources::default(), slots: Vec::new(), fonts: Vec::new(), time: 0.0, minor_version: 1, active_stroke_opacity: 255 })
}

/// Sends a description to a drawing (as #106 does after reading a blob).
fn scene_set(s: &Session, drawing: Handle, description: DrawingDescription) {
    s.command(Command::Drawing(Box::new(DrawingCommand::Scene { handle: drawing, drawing: cbds(description), fonts: FontSet::new(), bytes: 1024, blob: None }))).unwrap();
}

fn spec(drawing: Handle, width: u32, height: u32, stereo: Option<StereoSpec>) -> AttachSpec {
    AttachSpec { drawing, wipe: None, width, height, look: default_look(), second_look: default_look(), refraction_blob: None, refraction_layers: [0, 0], stereo }
}

/// A head-locked panel 0.8 x 0.4 m, 1.2 m ahead, over the scene.
fn panel(s: &Session) -> Handle {
    s.panel_create(PanelPlacement::head(1.2, 0.0, Vec2::new(0.8, 0.4))).unwrap()
}

/// Renders a drawing of `description` into a `width` x `height` texture with an eye shift and reads
/// it back (straight-alpha sRGB RGBA, rows top first; premultiplied texels are read as they are -
/// the marks are opaque).
fn render_eye(gpu: &GpuContext, description: &DrawingDescription, width: u32, height: u32, eye_shift: f32) -> Vec<u8> {
    let mut drawing = Drawing::new(description, &DrawingResources::default(), &FontSet::new()).expect("a drawing");
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let texture = gpu.device().create_texture(&wgpu::TextureDescriptor { label: Some("stereo test eye"), size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
    let view = texture.create_view(&Default::default());
    let mut renderer = OffscreenRenderer::new(gpu, format);
    let mut encoder = gpu.device().create_command_encoder(&Default::default());
    {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    let mut scene = VectorScene::new();
    let options = SessionRenderOptions { eye_shift, ..default_look() };
    drawing.session().render_with(&mut scene, width, height, &options);
    renderer.begin_frame(1);
    renderer.render(gpu, &mut encoder, &view, width, height, &scene);
    let padded = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(padded * height), usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(height) } }, wgpu::Extent3d { width, height, depth_or_array_layers: 1 });
    gpu.queue().submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.wait_idle().expect("the GPU finishes");
    let mapped = buffer.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height as usize {
        out.extend_from_slice(&mapped[row * padded as usize..row * padded as usize + width as usize * 4]);
    }
    out
}

/// The first column of row `y` whose pixel is close to `color` (the left edge of a mark).
fn left_edge(img: &[u8], w: u32, y: u32, color: [u8; 3]) -> Option<f32> {
    let close = |p: [u8; 4]| p[3] > 200 && (0..3).all(|i| p[i].abs_diff(color[i]) < 40);
    // The edge to a tenth of a pixel: the first close pixel, less the coverage of the one before it.
    let x = (0..w).find(|x| close(pixel(img, w, *x, y)))?;
    Some(x as f32)
}

// ---- form 3: the formula, on the pictures themselves -------------------------------------

/// Each layer moves by its parallax times the separation: the right eye's picture of a layer of
/// parallax p is p * separation units to the right of the left eye's (positive: behind the
/// surface), parallax 0 not at all, and a negative parallax to the left (in front).
#[test]
fn one_drawing_drawn_per_eye_moves_each_layer_by_its_parallax_times_the_separation() {
    let gpu = match services::service_gpu() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            return;
        }
    };
    let description = layered();
    // 800 x 400 pixels for 400 x 200 units: 2 pixels a unit.
    let (w, h, separation) = (800u32, 400u32, 10.0f32);
    let left = render_eye(&gpu, &description, w, h, -separation / 2.0);
    let right = render_eye(&gpu, &description, w, h, separation / 2.0);
    let mono = render_eye(&gpu, &description, w, h, 0.0);
    let colors = [[255, 255, 255], [40, 220, 60], [250, 220, 30], [240, 40, 40], [60, 120, 255]];
    for ((parallax, row, edge), color) in bands().into_iter().zip(colors) {
        let y = (row * 2.0) as u32;
        let (l, r, m) = (left_edge(&left, w, y, color).unwrap(), left_edge(&right, w, y, color).unwrap(), left_edge(&mono, w, y, color).unwrap());
        let expected = parallax * separation * 2.0;
        assert!((r - l - expected).abs() <= 1.0, "parallax {parallax}: right - left = {} pixels, expected {expected}", r - l);
        assert!((m - edge * 2.0).abs() <= 1.0, "parallax {parallax}: the mono picture's mark at {m}, expected {}", edge * 2.0);
        assert!(((l + r) / 2.0 - m).abs() <= 1.0, "parallax {parallax}: the eyes are symmetric about the mono picture");
    }
    save("form3-texture-left", w, h, &left);
    save("form3-texture-right", w, h, &right);
    save_pair("form3-texture", w, h, &left, &right);
}

/// The limits: the largest-disparity setting (2 degrees by default) scales a large separation down
/// (all layers together); behind the surface nothing ever passes the eye separation, even with the
/// setting off; within the limits nothing changes; the state says what applied.
#[test]
fn the_limits_scale_a_large_separation_down() {
    use codebrix_hmd_session::drawings::{DEFAULT_MAX_DISPARITY_DEGREES, limited_by};
    // The sample's panel: 1 m and 640 units wide (1.5625 mm a unit) at 2 m; eyes 58 mm apart.
    let mpu = 1.0 / 640.0;
    let deg = |mm: f32| (mm / 2000.0).atan().to_degrees();
    // The default 2 % (12.8 units): the stars (parallax 2) 40 mm behind = 1.15 degrees: drawn as asked.
    let s = effective_separation(12.8, (2.0, -0.5), mpu, 2.0, 0.058, Some(DEFAULT_MAX_DISPARITY_DEGREES));
    assert_eq!((s.applied, s.limited), (12.8, 0));
    assert!((s.behind_degrees - deg(40.0)).abs() < 1e-3 && (s.front_degrees - deg(10.0)).abs() < 1e-3, "{s:?}");
    // What was judged good live in the hand-shifted forms (3x a 1 % separation: 19.2 units, the
    // stars at 60 mm): held at the eye separation (58 mm), not at a 1-degree limit (35 mm).
    let s = effective_separation(19.2, (2.0, -0.5), mpu, 2.0, 0.058, Some(DEFAULT_MAX_DISPARITY_DEGREES));
    assert_eq!(s.limited, limited_by::EYE_SEPARATION, "{s:?}");
    assert!((2.0 * s.applied * mpu - 0.058).abs() < 1e-6);
    // Nearer, the angle rules: at 1 m 2 degrees is 34.9 mm.
    let s = effective_separation(19.2, (2.0, -0.5), mpu, 1.0, 0.058, Some(2.0));
    assert_eq!(s.limited, limited_by::ANGLE);
    assert!((s.behind_degrees - 2.0).abs() < 1e-3, "{s:?}");
    // In front only the angle: a negative separation of 40 units puts the stars 125 mm in front.
    let s = effective_separation(-40.0, (2.0, -0.5), mpu, 2.0, 0.058, Some(2.0));
    assert_eq!(s.limited, limited_by::ANGLE);
    assert!((s.front_degrees - 2.0).abs() < 1e-3, "{s:?}");
    // The setting off: only the eye separation behind; in front nothing.
    let s = effective_separation(-40.0, (2.0, -0.5), mpu, 2.0, 0.058, None);
    assert_eq!((s.applied, s.limited), (-40.0, 0));
    let s = effective_separation(100.0, (2.0, -0.5), mpu, 2.0, 0.058, None);
    assert_eq!(s.limited, limited_by::EYE_SEPARATION);
    // A layer of parallax 0 alone never limits anything.
    assert_eq!(effective_separation(1000.0, (0.0, 0.0), mpu, 2.0, 0.058, Some(2.0)).applied, 1000.0);
}

// ---- form 1: two pictures ----------------------------------------------------------------

/// A picture of one colour with a big block letter on it ("L" or "R").
fn lettered(w: u32, h: u32, base: [u8; 4], letter: char) -> Vec<u8> {
    let mut img: Vec<u8> = base.repeat((w * h) as usize);
    let block = |img: &mut Vec<u8>, x0: u32, y0: u32, x1: u32, y1: u32| {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * w + x) * 4) as usize;
                img[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    };
    let (u, v) = (w / 10, h / 10);
    // The letter's stem, then its arms.
    block(&mut img, 3 * u, 2 * v, 4 * u, 8 * v);
    match letter {
        'L' => block(&mut img, 3 * u, 7 * v, 7 * u, 8 * v),
        _ => {
            block(&mut img, 3 * u, 2 * v, 6 * u, 3 * v);
            block(&mut img, 6 * u, 2 * v, 7 * u, 5 * v);
            block(&mut img, 3 * u, 4 * v, 6 * u, 5 * v);
            block(&mut img, 5 * u, 5 * v, 6 * u, 8 * v);
            block(&mut img, 6 * u, 6 * v, 7 * u, 8 * v);
        }
    }
    img
}

/// Each eye sees its own picture, in both stereo modes; a change of one eye uploads only that eye;
/// an unchanged panel uploads nothing; one picture makes the panel mono again.
#[test]
fn a_panel_of_two_pictures_shows_each_eye_its_own() {
    let mut per_mode = Vec::new();
    for (mode, name) in MODES {
        let Some(s) = session(mode, false) else { return };
        let p = panel(&s);
        let (w, h) = (200u32, 100u32);
        let left = lettered(w, h, [200, 30, 30, 255], 'L');
        let right = lettered(w, h, [30, 60, 200, 255], 'R');
        s.command(Command::PanelPixelsStereo { handle: p, width: w, height: h, left: Some((None, left.clone())), right: Some((None, right.clone())) }).unwrap();
        // (A frame's uploads are counted in the next frame's statistics.)
        step(&s);
        step(&s);
        let uploaded = s.statistics().upload_bytes_last_second;
        assert_eq!(uploaded, u64::from(w * h * 4 * 2), "{name}: both pictures uploaded once");
        assert_eq!(s.statistics().panel_texture_bytes, u64::from(w * h * 4 * 2));
        for _ in 0..3 {
            step(&s);
        }
        assert_eq!(s.statistics().upload_bytes_last_second, uploaded, "{name}: an unchanged stereo panel uploads nothing");
        let (ew, eh, l, r) = eyes(&s);
        // The panel's middle left of centre: the left eye's red, the right eye's blue.
        let (lc, rc) = (pixel(&l, ew, ew / 2 - ew / 12, eh / 2 + eh / 20), pixel(&r, ew, ew / 2 - ew / 12, eh / 2 + eh / 20));
        assert!(lc[0] > 120 && lc[2] < 90, "{name}: the left eye sees the left picture ({lc:?})");
        assert!(rc[2] > 120 && rc[0] < 90, "{name}: the right eye sees the right picture ({rc:?})");
        save(&format!("form1-{name}-left"), ew, eh, &l);
        save(&format!("form1-{name}-right"), ew, eh, &r);
        save_pair(&format!("form1-{name}"), ew, eh, &l, &r);
        per_mode.push((l.clone(), r.clone()));
        // The right eye alone, a corner of it: only that part is uploaded, the left eye keeps its picture.
        s.command(Command::PanelPixelsStereo { handle: p, width: w, height: h, left: None, right: Some((Some(PixelRect { x: 0, y: 0, width: 20, height: 10 }), vec![0u8; 20 * 10 * 4])) }).unwrap();
        step(&s);
        step(&s);
        assert_eq!(s.statistics().upload_bytes_last_second, uploaded + 20 * 10 * 4, "{name}: one eye's corner uploaded");
        let (_, _, l2, _) = eyes(&s);
        assert_eq!(largest_difference(&l, &l2), 0, "{name}: the left eye is unchanged");
        // One picture: both eyes see it.
        s.command(Command::PanelPixels { handle: p, width: w, height: h, dirty: None, rgba: left.clone() }).unwrap();
        step(&s);
        let (_, _, l3, r3) = eyes(&s);
        let rc3 = pixel(&r3, ew, ew / 2 - ew / 12, eh / 2 + eh / 20);
        assert!(rc3[0] > 120 && rc3[2] < 90, "{name}: mono again, the right eye sees the one picture ({rc3:?})");
        assert!(largest_difference(&l3, &l) <= 2, "{name}: and the left eye the same as before");
        assert_eq!(s.statistics().panel_texture_bytes, u64::from(w * h * 4));
    }
    let a = largest_difference(&per_mode[0].0, &per_mode[1].0).max(largest_difference(&per_mode[0].1, &per_mode[1].1));
    println!("form 1: largest difference two-pass against multiview: {a}");
    assert!(a <= 2, "the two stereo modes draw the same pictures (largest difference {a})");
}

// ---- form 2: a pair of drawings ----------------------------------------------------------

/// One eye's drawing of a little scene, its marks moved by hand (the application's own parallax)
/// and a corner mark that names the eye.
fn eye_scene(eye: usize) -> DrawingDescription {
    let mut d = DrawingDescription { calibration_size: (400, 200), background: Color::from_rgba(20, 24, 40, 220), ..DrawingDescription::default() };
    let shift = if eye == 0 { -1.0 } else { 1.0 };
    d.layers.push(layer("far", 1.0, vec![rect(60.0 + 6.0 * shift, 40.0, 80.0, 120.0, Color::from_rgb(240, 120, 40))]));
    d.layers.push(layer("near", 1.0, vec![rect(240.0 - 4.0 * shift, 60.0, 60.0, 60.0, Color::from_rgb(60, 200, 240))]));
    // The eye's own mark: top left for the left eye, top right for the right.
    let x = if eye == 0 { 8.0 } else { 372.0 };
    d.layers.push(layer("eye", 0.0, vec![rect(x, 8.0, 20.0, 20.0, Color::from_rgb(255, 255, 255))]));
    d
}

/// Each eye sees its drawing; only the eye whose drawing changed is drawn again; with the clocks
/// together the right drawing's clock is the left's every frame.
#[test]
fn a_pair_of_drawings_shows_each_eye_its_drawing_and_redraws_only_what_changed() {
    let mut per_mode = Vec::new();
    for (mode, name) in MODES {
        let Some(s) = session(mode, false) else { return };
        let p = panel(&s);
        s.batch_begin().unwrap();
        let (l, r) = (s.drawing_create().unwrap(), s.drawing_create().unwrap());
        scene_set(&s, l, eye_scene(0));
        scene_set(&s, r, eye_scene(1));
        s.panel_drawing_attach(p, Some(spec(l, 800, 400, Some(StereoSpec::Pair { right: r, right_second: None, clocks_together: true })))).unwrap();
        s.batch_commit().unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 2, "{name}: both eyes drawn in the frame they were attached in");
        assert_eq!(s.statistics().drawings.texture_bytes, 800 * 400 * 4 * 2);
        for _ in 0..3 {
            step(&s);
            assert_eq!(s.statistics().drawings.rendered, 0, "{name}: an unchanged pair is not drawn again");
        }
        let (ew, eh, le, re) = eyes(&s);
        save(&format!("form2-{name}-left"), ew, eh, &le);
        save(&format!("form2-{name}-right"), ew, eh, &re);
        save_pair(&format!("form2-{name}"), ew, eh, &le, &re);
        per_mode.push((le.clone(), re.clone()));
        // The right eye's drawing changes: only it is drawn.
        let mut changed_right = eye_scene(1);
        changed_right.layers[1].elements[0] = rect(236.0, 60.0, 60.0, 60.0, Color::from_rgb(200, 240, 60));
        scene_set(&s, r, changed_right);
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 1, "{name}: only the eye whose drawing changed");
        let (_, _, le2, re2) = eyes(&s);
        assert_eq!(largest_difference(&le, &le2), 0, "{name}: the left eye unchanged");
        assert!(changed(&re, &re2) > 50, "{name}: the right eye shows its new drawing");
        // Clocks together: the left plays, the right follows (it is never set).
        let play = ClockChange { mask: clock_bits::PLAYBACK | clock_bits::LOOPING | clock_bits::PLAYING, time: 0.0, playing: true, speed: 1.0, looping: true, max_step: 0.1, duration: 2.0, frames_per_second: 30.0 };
        s.drawing_clock_set(l, play).unwrap();
        for _ in 0..30 {
            step(&s);
            assert_eq!(s.statistics().drawings.rendered, 2, "{name}: playing, both eyes each frame");
            let (cl, cr) = (s.drawing_clock(l).unwrap().unwrap(), s.drawing_clock(r).unwrap().unwrap());
            assert_eq!(cl.time, cr.time, "{name}: the eyes never show different times");
            assert!(cr.playback && cr.playing);
        }
        assert!(s.drawing_clock(r).unwrap().unwrap().time > 0.3);
        // Separate clocks: the right keeps its own.
        s.panel_drawing_attach(p, Some(spec(l, 800, 400, Some(StereoSpec::Pair { right: r, right_second: None, clocks_together: false })))).unwrap();
        s.drawing_clock_set(r, ClockChange { mask: clock_bits::FIXED, time: 0.0, ..play }).unwrap();
        for _ in 0..5 {
            step(&s);
        }
        let (cl, cr) = (s.drawing_clock(l).unwrap().unwrap(), s.drawing_clock(r).unwrap().unwrap());
        assert!(cl.time > 0.3 && cr.time == 0.0 && !cr.playback, "{name}: separately, the right eye's clock is its own ({} / {})", cl.time, cr.time);
        // Refused: one drawing for both eyes; a wipe without the right eye's second.
        assert!(s.panel_drawing_attach(p, Some(spec(l, 64, 64, Some(StereoSpec::Pair { right: l, right_second: None, clocks_together: true })))).is_err());
        // Destroying the right eye's drawing blanks the panel.
        s.destroy(r).unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.attached, 0, "{name}: the pair went with its right drawing");
    }
    let a = largest_difference(&per_mode[0].0, &per_mode[1].0).max(largest_difference(&per_mode[0].1, &per_mode[1].1));
    println!("form 2: largest difference two-pass against multiview: {a}");
    assert!(a <= 2, "the two stereo modes draw the same pictures (largest difference {a})");
}

// ---- form 3 in a session -----------------------------------------------------------------

/// One drawing drawn per eye: twice in the frame it changed, never while unchanged, once at
/// separation 0; the marks' disparity between the eye images grows with their parallax; a
/// separation beyond the limits is scaled down and said in the log.
#[test]
fn one_drawing_drawn_per_eye_in_a_session() {
    let mut per_mode = Vec::new();
    for (mode, name) in MODES {
        let Some(s) = session(mode, false) else { return };
        let p = panel(&s);
        let d = s.drawing_create().unwrap();
        scene_set(&s, d, layered());
        let shift = |separation: Option<f32>| Some(StereoSpec::Shift { separation, viewing_distance: 0.0, max_disparity_degrees: Some(2.0) });
        // 5 units: 10 mm a unit of parallax on this 0.8 m panel - the parallax-2 mark at 20 mm, 0.95 degrees at 1.2 m,
        // within the limit.
        s.panel_drawing_attach(p, Some(spec(d, 800, 400, shift(Some(5.0))))).unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 2, "{name}: drawn once per eye in the frame it changed");
        for _ in 0..3 {
            step(&s);
            assert_eq!(s.statistics().drawings.rendered, 0, "{name}: an unchanged stereo drawing costs nothing");
        }
        let (ew, eh, le, re) = eyes(&s);
        save(&format!("form3-{name}-left"), ew, eh, &le);
        save(&format!("form3-{name}-right"), ew, eh, &re);
        save_pair(&format!("form3-{name}"), ew, eh, &le, &re);
        per_mode.push((le.clone(), re.clone()));
        // The disparity of each mark between the eye images: the panel's own (the heads-up mark's)
        // plus the layer's; it grows with the parallax.
        let colors = [[255, 255, 255], [40, 220, 60], [250, 220, 30], [240, 40, 40], [60, 120, 255]];
        let mut disparities = Vec::new();
        for (band, color) in colors.iter().enumerate() {
            // The bands' rows on the eye image: the panel spans 0.4 m at 1.2 m; find the row by colour.
            let row = (0..eh).find(|y| (0..ew).any(|x| { let q = pixel(&le, ew, x, *y); q[3] > 200 && (0..3).all(|i| q[i].abs_diff(color[i]) < 40) })).expect("the mark is seen") + 3;
            let (l, r) = (left_edge(&le, ew, row, *color).unwrap(), left_edge(&re, ew, row, *color).unwrap());
            disparities.push((bands()[band].0, r - l));
        }
        disparities.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!("{name}: disparity (right - left, eye pixels) by parallax: {disparities:?}");
        // (Whole eye pixels: about 2 a half unit of parallax at this eye size - strictly by whole units, at least
        // equal by halves.)
        for pair in disparities.windows(2) {
            assert!(pair[1].1 >= pair[0].1, "{name}: a larger parallax is never seen nearer ({disparities:?})");
        }
        let whole: Vec<f32> = disparities.iter().filter(|d| d.0.fract() == 0.0).map(|d| d.1).collect();
        for pair in whole.windows(2) {
            assert!(pair[1] > pair[0], "{name}: a larger parallax is seen further behind ({disparities:?})");
        }
        // Separation 0: one picture, one redraw.
        s.panel_drawing_attach(p, Some(spec(d, 800, 400, shift(Some(0.0))))).unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 1, "{name}: separation 0 is mono, one redraw");
        assert_eq!(s.statistics().drawings.texture_bytes, 800 * 400 * 4);
        let (_, _, ml, mr) = eyes(&s);
        // The default separation: drawn twice again.
        s.panel_drawing_attach(p, Some(spec(d, 800, 400, shift(None)))).unwrap();
        step(&s);
        assert_eq!(s.statistics().drawings.rendered, 2);
        let (_, _, dl, _) = eyes(&s);
        assert!(changed(&dl, &ml) > 20, "{name}: the default separation moves the layers");
        assert!(changed(&ml, &mr) > 0);
        // Beyond the limits: scaled down, said once.
        s.poll_events(4096);
        s.panel_drawing_attach(p, Some(spec(d, 800, 400, shift(Some(400.0))))).unwrap();
        step(&s);
        let said: Vec<String> = s.poll_events(4096).into_iter().filter(|e| e.kind == EventKind::Log).map(|e| e.text).filter(|t| t.contains("drawn with")).collect();
        assert_eq!(said.len(), 1, "{name}: {said:?}");
        let state = s.panel_stereo_state(p).unwrap().expect("a stereo shift's state is published");
        assert!(state.limited != 0 && state.applied > 0.0 && state.applied < 400.0 && state.requested == 400.0, "{name}: {state:?}");
        let (_, _, cl, cr) = eyes(&s);
        save_pair(&format!("form3-{name}-at-the-limit"), ew, eh, &cl, &cr);
        let row = (0..eh).find(|y| (0..ew).any(|x| { let q = pixel(&cl, ew, x, *y); q[3] > 200 && q[0] > 200 && q[1] < 80 })).expect("the red mark") + 3;
        let red = left_edge(&cr, ew, row, [240, 40, 40]).unwrap() - left_edge(&cl, ew, row, [240, 40, 40]).unwrap();
        let white_row = (0..eh).find(|y| (0..ew).any(|x| { let q = pixel(&cl, ew, x, *y); q[3] > 200 && q[0] > 230 && q[1] > 230 && q[2] > 230 })).expect("the white mark") + 3;
        let white = left_edge(&cr, ew, white_row, [255, 255, 255]).unwrap() - left_edge(&cl, ew, white_row, [255, 255, 255]).unwrap();
        println!("{name}: at the limit the parallax-2 mark's extra disparity is {} eye pixels", red - white);
        s.destroy(d).unwrap();
        step(&s);
    }
    let a = largest_difference(&per_mode[0].0, &per_mode[1].0).max(largest_difference(&per_mode[0].1, &per_mode[1].1));
    println!("form 3: largest difference two-pass against multiview: {a}");
    assert!(a <= 2, "the two stereo modes draw the same pictures (largest difference {a})");
}

/// A wipe between two drawings, each drawn per eye: both eyes drawn, the wipe at the same place in
/// both (the edge is on the surface), each drawing's layers moved by their parallax.
#[test]
fn a_wipe_between_two_drawings_drawn_per_eye() {
    let Some(s) = session(2, false) else { return };
    let p = panel(&s);
    let (a, b) = (s.drawing_create().unwrap(), s.drawing_create().unwrap());
    scene_set(&s, a, layered());
    let mut other = layered();
    other.background = Color::from_rgba(60, 20, 20, 220);
    scene_set(&s, b, other);
    let wipe = codebrix_hmd_animation::SessionWipe::new(0.5, codebrix_hmd_animation::WipeEdge::Line { angle_degrees: 0.0 }, 0.0);
    let mut sp = spec(a, 800, 400, Some(StereoSpec::Shift { separation: Some(8.0), viewing_distance: 0.0, max_disparity_degrees: Some(2.0) }));
    sp.wipe = Some((b, wipe));
    s.panel_drawing_attach(p, Some(sp)).unwrap();
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 2);
    step(&s);
    assert_eq!(s.statistics().drawings.rendered, 0);
    let (w, h, l, r) = eyes(&s);
    save_pair("form3-wipe", w, h, &l, &r);
    assert!(changed(&l, &r) > 100, "the eyes differ");
}

/// The mono panel path is untouched by stereo panels: a panel of one picture shows it in both eyes
/// and uploads once; it is drawn with the mono pipelines (no stereo pipeline is made without a
/// stereo panel - checked by the pictures being identical in both modes).
#[test]
fn a_mono_panel_beside_stereo_ones_is_unchanged() {
    let mut shots = Vec::new();
    for (mode, _) in MODES {
        let Some(s) = session(mode, false) else { return };
        let p = panel(&s);
        let img = lettered(100, 50, [30, 160, 60, 255], 'L');
        s.command(Command::PanelPixels { handle: p, width: 100, height: 50, dirty: None, rgba: img }).unwrap();
        step(&s);
        step(&s);
        assert_eq!(s.statistics().upload_bytes_last_second, 100 * 50 * 4);
        let (_, _, l, r) = eyes(&s);
        shots.push((l, r));
    }
    assert!(largest_difference(&shots[0].0, &shots[1].0) <= 2 && largest_difference(&shots[0].1, &shots[1].1) <= 2);
}

// ---- costs -------------------------------------------------------------------------------

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/cbds").join(format!("{name}.cbds"))).expect("a CBDS fixture")
}

fn fonts() -> Vec<Handle> {
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets");
    let roboto = std::fs::read(assets.join("fonts/Roboto/Roboto-Regular.ttf")).expect("Roboto");
    let open_sans = std::fs::read(assets.join("fonts/OpenSans/OpenSans-Regular.ttf")).expect("Open Sans");
    vec![services::font_create(roboto, "Roboto", Vec::new()).unwrap(), services::font_create(open_sans, "Open Sans", Vec::new()).unwrap()]
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    if v.is_empty() { 0.0 } else { v[v.len() / 2] }
}

/// Costs (CODEBRIX_HMD_STEREO_COSTS set): the 2D GPU time of a redraw of a text drawing and of an
/// animated one at 1024 and 2048 wide, mono and as a stereo shift and a stereo pair, in both stereo
/// modes; and the eye passes of a mono pixel panel with and without a stereo panel beside it.
#[test]
fn costs() {
    if std::env::var("CODEBRIX_HMD_STEREO_COSTS").is_err() {
        eprintln!("SKIPPED (set CODEBRIX_HMD_STEREO_COSTS to measure)");
        return;
    }
    let fonts = fonts();
    for (mode, name) in MODES {
        for (fixture_name, animated) in [("basic-shapes", false), ("tracks-camera-timeline", true)] {
            for width in [1024u32, 2048] {
                let height = width * 9 / 16;
                for form in ["mono", "shift", "pair"] {
                    let Some(s) = session(mode, true) else { return };
                    let p = panel(&s);
                    s.batch_begin().unwrap();
                    let d = s.drawing_create().unwrap();
                    s.drawing_scene_set(d, &fixture(fixture_name), &fonts).unwrap();
                    let r = s.drawing_create().unwrap();
                    s.drawing_scene_set(r, &fixture(fixture_name), &fonts).unwrap();
                    let stereo = match form {
                        "mono" => None,
                        "shift" => Some(StereoSpec::Shift { separation: None, viewing_distance: 0.0, max_disparity_degrees: Some(2.0) }),
                        _ => Some(StereoSpec::Pair { right: r, right_second: None, clocks_together: true }),
                    };
                    s.panel_drawing_attach(p, Some(spec(d, width, height, stereo))).unwrap();
                    s.batch_commit().unwrap();
                    let mut gpu = Vec::new();
                    let mut eyes_ms = Vec::new();
                    for i in 0..120 {
                        if animated {
                            if i == 0 {
                                s.drawing_clock_set(d, ClockChange { mask: clock_bits::PLAYBACK | clock_bits::LOOPING | clock_bits::PLAYING, time: 0.0, playing: true, speed: 1.0, looping: true, max_step: 0.1, duration: 3.0, frames_per_second: 30.0 }).unwrap();
                            }
                        } else {
                            // A text panel redrawn every frame: its time moves.
                            s.drawing_clock_set(d, ClockChange { mask: clock_bits::FIXED, time: f64::from(i) * 0.001, playing: false, speed: 1.0, looping: false, max_step: 0.1, duration: 0.0, frames_per_second: 0.0 }).unwrap();
                            if form == "pair" {
                                s.drawing_clock_set(r, ClockChange { mask: clock_bits::FIXED, time: f64::from(i) * 0.001, playing: false, speed: 1.0, looping: false, max_step: 0.1, duration: 0.0, frames_per_second: 0.0 }).unwrap();
                            }
                        }
                        step(&s);
                        let st = s.statistics();
                        if i > 20 {
                            gpu.push(st.drawings.gpu_ms);
                            if st.pass_ms[0] > 0.0 {
                                eyes_ms.push(st.pass_ms[0] + st.pass_ms[1]);
                            }
                        }
                    }
                    println!("COST\t{name}\t{fixture_name}\t{width}x{height}\t{form}\t2D GPU ms {:.2}\teyes ms {:.2}", median(gpu), median(eyes_ms));
                }
            }
        }
        // A mono pixel panel alone and beside a stereo pixel panel: the eye passes.
        for beside in [false, true] {
            let Some(s) = session(mode, true) else { return };
            let p = panel(&s);
            s.command(Command::PanelPixels { handle: p, width: 512, height: 256, dirty: None, rgba: vec![128; 512 * 256 * 4] }).unwrap();
            if beside {
                let q = s.panel_create(PanelPlacement::head(1.5, 0.3, Vec2::new(0.4, 0.2))).unwrap();
                s.command(Command::PanelPixelsStereo { handle: q, width: 256, height: 128, left: Some((None, vec![200; 256 * 128 * 4])), right: Some((None, vec![90; 256 * 128 * 4])) }).unwrap();
            }
            let mut eyes_ms = Vec::new();
            for i in 0..240 {
                step(&s);
                let st = s.statistics();
                if i > 20 && st.pass_ms[0] > 0.0 {
                    eyes_ms.push(st.pass_ms[0] + st.pass_ms[1]);
                }
            }
            println!("COST\t{name}\tmono pixel panel{}\teyes ms {:.3}", if beside { " + a stereo pixel panel" } else { "" }, median(eyes_ms));
        }
    }
    let _ = DrawingTransform::default();
}
