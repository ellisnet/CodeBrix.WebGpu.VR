//! GPU PROOFS OF THE CBDS PAIR: the committed fixtures (tests/assets/cbds, written by the managed side's
//! `CbdsFixtureTests`) read by the reader, built into drawings with the repository's test fonts (Roboto, Open Sans)
//! and rendered through the drawing export (the offscreen renderer) at the times the managed side's
//! `CbdsDrawings.ProofTimes` names, 1280 x 720, to PNGs in $CODEBRIX_HMD_CAPTURES/cbds-proofs (else the system
//! temporary folder). The PNGs are compared by eye with the same drawings rendered by the managed library's CPU
//! renderer. Skipped (with SKIPPED printed) on a machine without a Vulkan adapter.

mod support;

use std::path::PathBuf;

use codebrix_hmd_animation::vr::cbds;
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_gpu::wgpu;

fn fonts() -> FontSet {
    let assets = support::test_assets().join("fonts");
    let mut set = FontSet::new();
    for file in ["Roboto/Roboto-Regular.ttf", "OpenSans/OpenSans-Regular.ttf"] {
        set.add(std::fs::read(assets.join(file)).expect("the repository's test fonts"), None, &[]).unwrap();
    }
    set
}

fn output() -> PathBuf {
    let dir = match std::env::var("CODEBRIX_HMD_CAPTURES") {
        Ok(d) if !d.is_empty() => PathBuf::from(d).join("cbds-proofs"),
        _ => std::env::temp_dir().join("codebrix-hmd-cbds-proofs"),
    };
    std::fs::create_dir_all(&dir).expect("the proof folder can be made");
    dir
}

#[test]
fn the_fixtures_render_at_their_proof_times() {
    let Some(p) = support::proof() else { return };
    let fonts = fonts();
    let cases: [(&str, &[f64]); 29] = [
        ("basic-shapes", &[0.0]),
        ("tracks-camera-timeline", &[0.0, 1.0, 2.0, 3.0]),
        ("pictures-effects-transition", &[0.5, 1.5, 2.5]),
        ("text-trains-staggers", &[0.2, 1.0, 2.5]),
        ("noise-brushstrokes", &[0.3, 1.2, 3.0]),
        ("looks-water-safe-areas", &[0.5, 1.5, 2.5]),
        ("svg-lottie-captions", &[0.5, 1.2, 2.6]),
        ("formations", &[0.6, 1.4, 3.5]),
        ("iris-morphs-pieces", &[0.6, 1.0, 2.4]),
        ("angled-wipe", &[0.5, 1.5, 2.5]),
        ("live-ownership", &[0.3, 1.0, 2.0]),
        ("per-cluster-text", &[0.5]),
        ("background-clear", &[0.0]),
        ("svg-node-tree", &[0.0]),
        ("water-picture", &[0.0]),
        // The 2D renderer's own features (the managed side's CbdsRendererDrawings).
        ("picture-edges", &[0.0]),
        ("svg-masks-images", &[0.0]),
        ("svg-patterns", &[0.0]),
        ("svg-filter-primitives", &[0.0]),
        ("svg-filter-blur", &[0.0]),
        ("svg-filter-lighting", &[0.0]),
        ("svg-filter-morphology", &[0.0]),
        ("svg-filter-convolve", &[0.0]),
        ("svg-filter-displacement", &[0.0]),
        ("svg-filter-tile", &[0.0]),
        ("svg-filter-turbulence", &[0.0]),
        ("svg-filter-combo-paper", &[0.0]),
        ("svg-filter-combo-wobble", &[0.0]),
        ("svg-external-documents", &[0.0]),
    ];
    let dir = output();
    for (name, times) in cases {
        let blob = std::fs::read(support::test_assets().join("cbds").join(format!("{name}.cbds"))).expect("a committed fixture");
        let read = cbds::read_with_fonts(&blob, &fonts, &|slot| Err(cbds::CbdsError::new(format!("handle {} is not embedded", slot.handle)))).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut drawing = Drawing::new(&read.description, &read.resources, &fonts).unwrap_or_else(|e| panic!("{name}: {e}"));
        for &t in times {
            drawing.set_time(t);
            let rgba = drawing.export_pixels(&p.gpu, 1280, 720).unwrap_or_else(|e| panic!("{name} at {t}: {e}"));
            let inked = rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
            assert!(inked > 1000, "{name} at {t} s drew almost nothing");
            std::fs::write(dir.join(format!("native-{name}-t{t:.2}.png")), support::png::encode_rgba(1280, 720, &rgba)).expect("the PNG can be written");
        }
    }
}

fn read_fixture(name: &str, fonts: &FontSet, resolve: &dyn Fn(&cbds::ResourceSlot) -> Result<cbds::ResolvedResource, cbds::CbdsError>) -> cbds::CbdsDrawing {
    let blob = std::fs::read(support::test_assets().join("cbds").join(format!("{name}.cbds"))).expect("a committed fixture");
    cbds::read_with_fonts(&blob, fonts, resolve).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * width + x) * 4) as usize;
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

/// A LIVE picture: the description names it once (not embedded: the resolver hands over the stand-in of a native
/// live picture); writing new pixels into the live picture changes the next render WITHOUT a new description. The
/// ownership map's owners show their colours (with the layer's 100/255 opacity over the background).
#[test]
fn a_live_picture_changes_in_place_and_an_ownership_map_shows_its_owners() {
    let Some(p) = support::proof() else { return };
    let fonts = fonts();
    let mut blob = std::fs::read(support::test_assets().join("cbds").join("live-ownership.cbds")).unwrap();
    // RSRC 0 named by handle 7 instead of embedded
    let count = u32::from_le_bytes(blob[8..12].try_into().unwrap()) as usize;
    let rsrc = (0..count).map(|i| 32 + i * 24).find(|e| &blob[*e..*e + 4] == b"RSRC").map(|e| u32::from_le_bytes(blob[e + 16..e + 20].try_into().unwrap()) as usize).unwrap();
    blob[rsrc + 8..rsrc + 16].copy_from_slice(&7u64.to_le_bytes());
    blob[rsrc + 28..rsrc + 32].copy_from_slice(&0u32.to_le_bytes());
    let live = codebrix_hmd_animation::images::LivePicture::new(64, 32).unwrap();
    live.write(&[255, 0, 0, 255].repeat(64 * 32)).unwrap();
    let read = cbds::read_with_fonts(&blob, &fonts, &|_| Ok(cbds::ResolvedResource::Picture(live.image_source()))).unwrap();
    let mut drawing = Drawing::new(&read.description, &read.resources, &fonts).unwrap();
    drawing.set_time(2.0);
    let (w, h) = (1280, 720);
    let red = drawing.export_pixels(&p.gpu, w, h).unwrap();
    live.write(&[0, 0, 255, 255].repeat(64 * 32)).unwrap();
    let blue = drawing.export_pixels(&p.gpu, w, h).unwrap();
    let (a, b) = (pixel(&red, w, 300, 180), pixel(&blue, w, 300, 180));
    assert!(a[0] > 100 && a[2] < 80, "the live picture drew red first: {a:?}");
    assert!(b[2] > 100 && b[0] < 80, "and blue after the write, the description unchanged: {b:?}");
    // owners: 0 red (x < 10 of 32), 1 green (top of 10..20), 2 blue (bottom of 10..20, and 20..28)
    let at = |mx: f32, my: f32| pixel(&blue, w, (640.0 + mx * 18.0) as u32, (60.0 + my * 18.0) as u32);
    let (o0, o1, o2) = (at(5.0, 8.0), at(15.0, 4.0), at(24.0, 8.0));
    assert!(o0[0] > o0[1] && o0[0] > o0[2], "owner 0 is red: {o0:?}");
    assert!(o1[1] > o1[0] && o1[1] > o1[2], "owner 1 is green: {o1:?}");
    assert!(o2[2] > o2[0] && o2[2] > o2[1], "owner 2 is blue: {o2:?}");
    std::fs::write(output().join("native-live-ownership-after-write.png"), support::png::encode_rgba(w, h, &blue)).unwrap();
}

/// The WIPE BETWEEN TWO DRAWINGS (C# `SessionWipe`): two drawings rendered into one texture through
/// `Drawing::render_wipe` - a 30-degree edge with a 48-pixel band at progress 0.5, and an iris at 0.3.
#[test]
fn two_drawings_wipe_into_each_other() {
    let Some(mut p) = support::proof() else { return };
    let fonts = fonts();
    let none = |slot: &cbds::ResourceSlot| Err(cbds::CbdsError::new(format!("handle {} is not embedded", slot.handle)));
    let a = read_fixture("basic-shapes", &fonts, &none);
    let b = read_fixture("formations", &fonts, &none);
    let mut first = Drawing::new(&a.description, &a.resources, &fonts).unwrap();
    let mut second = Drawing::new(&b.description, &b.resources, &fonts).unwrap();
    second.set_time(3.5);
    let (w, h) = (1280u32, 720u32);
    for (name, wipe) in [
        ("line", codebrix_hmd_animation::SessionWipe::new(0.5, codebrix_hmd_animation::WipeEdge::Line { angle_degrees: 30.0 }, 48.0)),
        ("iris", codebrix_hmd_animation::SessionWipe::new(0.3, codebrix_hmd_animation::WipeEdge::Circle { center: codebrix_hmd_animation::PointF::new(640.0, 360.0) }, 48.0)),
    ] {
        let mut encoder = p.gpu.device().create_command_encoder(&codebrix_hmd_gpu::wgpu::CommandEncoderDescriptor { label: Some("wipe proof") });
        let view = p.target(w, h).1.clone();
        first.render_wipe(&mut second, &wipe, &p.gpu, &mut p.renderer, &mut encoder, &view, w, h);
        p.gpu.queue().submit([encoder.finish()]);
        p.renderer.encoder_submitted();
        p.gpu.wait_idle().unwrap();
        p.check_errors();
        let rgba = p.read();
        // the first drawing's background (24, 28, 40) on one side, the second's (18, 22, 34) on the other
        let (left, right) = if name == "line" { (pixel(&rgba, w, 20, 20), pixel(&rgba, w, 1260, 700)) } else { (pixel(&rgba, w, 20, 20), pixel(&rgba, w, 640, 360)) };
        assert_ne!(left, right, "{name}: the two drawings show on the two sides");
        std::fs::write(output().join(format!("native-wipe-{name}.png")), support::png::encode_rgba(w, h, &rgba)).unwrap();
    }
}

/// THE BACKGROUND as C# composes it: the description's background picture (a camera-style BGRA frame, opaque as C#
/// makes it) stretched over the drawing rectangle over the background fill, under the layers; and the surface clear
/// colour (translucent green) over the whole output where the 400 x 300 drawing leaves margins in an 800 x 400
/// texture - drawn by a PANEL's render (C#'s live render clears its canvas), never by an export (C#'s exports start
/// from transparent).
#[test]
fn a_background_picture_and_the_surface_clear_colour_are_drawn_as_the_source_library_draws_them() {
    let Some(mut p) = support::proof() else { return };
    let fonts = fonts();
    let read = read_fixture("background-clear", &fonts, &|slot| Err(cbds::CbdsError::new(format!("handle {} is not embedded", slot.handle))));
    assert!(read.description.background_image.is_some(), "the fixture has a background picture");
    let mut drawing = Drawing::new(&read.description, &read.resources, &fonts).unwrap();
    let (w, h) = (800u32, 400u32);
    // As a panel shows it: the texture cleared to transparent, the drawing rendered into it.
    let mut renderer = codebrix_hmd_animation::rendering::OffscreenRenderer::new(&p.gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut encoder = p.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("background proof") });
    p.clear(&mut encoder, w, h, [0.0; 4]);
    let view = p.target(w, h).1.clone();
    drawing.render_always(&p.gpu, &mut renderer, &mut encoder, &view, w, h);
    p.gpu.queue().submit([encoder.finish()]);
    p.gpu.wait_idle().unwrap();
    p.check_errors();
    let panel = p.read();
    let export = drawing.export_pixels(&p.gpu, w, h).unwrap();
    let dir = output();
    std::fs::write(dir.join("native-background-clear-panel.png"), support::png::encode_rgba(w, h, &panel)).unwrap();
    std::fs::write(dir.join("native-background-clear-export.png"), support::png::encode_rgba(w, h, &export)).unwrap();

    // The margins: the clear colour on the panel (alpha 160), nothing in the export.
    let margin = pixel(&panel, w, 40, 200);
    assert!(margin[0] < 10 && (150..=170).contains(&margin[1]) && (80..=100).contains(&margin[2]) && (155..=165).contains(&margin[3]), "{margin:?}");
    assert_eq!(pixel(&export, w, 40, 200)[3], 0);
    // Inside the drawing rectangle (x 133..667) the picture, stretched and smoothly sampled, covers the fill: its
    // green top-left corner and its red top-right corner.
    for rgba in [&panel, &export] {
        let (left, right) = (pixel(rgba, w, 140, 5), pixel(rgba, w, 660, 5));
        assert!(left[3] == 255 && left[1] > 180 && left[0] < 120, "left {left:?}");
        assert!(right[3] == 255 && right[0] > 200 && right[1] < 90, "right {right:?}");
    }
    // The layers are on top: the circle's ring at its left edge (centre 200,150 r 60 -> output 400,200, r 80).
    let ring = pixel(&panel, w, 320, 200);
    assert!(ring[0] > 200 && ring[1] > 200, "ring {ring:?}");

    // ORDER: a translucent picture (its left half transparent, its right half white at half alpha) over the
    // fill (40, 50, 80): the fill shows through the left half and is lightened under the right half.
    let mut translucent = read.clone();
    let i = translucent.description.background_image.unwrap();
    let px: Vec<u8> = (0..8 * 8).flat_map(|k| if k % 8 < 4 { [255, 0, 0, 0] } else { [255, 255, 255, 128] }).collect();
    translucent.resources.images[i] = codebrix_hmd_animation::images::ImageSource::from_rgba(&px, 8, 8).unwrap();
    let mut drawing = Drawing::new(&translucent.description, &translucent.resources, &fonts).unwrap();
    let export = drawing.export_pixels(&p.gpu, w, h).unwrap();
    std::fs::write(dir.join("native-background-clear-translucent-picture.png"), support::png::encode_rgba(w, h, &export)).unwrap();
    let (left, right) = (pixel(&export, w, 180, 30), pixel(&export, w, 620, 30));
    assert!(left[0].abs_diff(40) <= 2 && left[1].abs_diff(50) <= 2 && left[2].abs_diff(80) <= 2 && left[3] == 255, "the fill under a transparent picture {left:?}");
    assert!(right[3] == 255 && right[0] > 120 && right[0] < 230 && right[2] > right[0] - 20, "half white over the fill {right:?}");
}
