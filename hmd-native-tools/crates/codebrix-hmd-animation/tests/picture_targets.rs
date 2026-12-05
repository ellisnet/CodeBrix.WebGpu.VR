//! GPU PROOF OF SEVERAL RENDERS IN ONE ENCODER: two picture targets drawn by the SAME renderer
//! (`OffscreenRenderer::render_picture`), then the drawing that shows both, all recorded into one
//! command encoder and submitted once - the order the renderer's documentation promises. Each
//! render must draw ITS OWN scene: the per-render data (view, vertices, paints) is uploaded in the
//! encoder's order, not with `Queue::write_buffer` (which runs before every command of the
//! submit, so every render would see the last one's data). Skipped (with SKIPPED printed) on a
//! machine without a Vulkan adapter.

mod support;

use codebrix_hmd_animation::images::ImageSampling;
use codebrix_hmd_animation::peniko::{Brush, Fill};
use codebrix_hmd_animation::kurbo::{Affine, Rect};
use codebrix_hmd_animation::rendering::{PictureTarget, VectorScene};
use codebrix_hmd_animation::shapes::ImageShape;
use codebrix_hmd_animation::{Color, DrawingSession, DrawingSessionOptions, RectangleF};
use codebrix_hmd_gpu::wgpu;

/// A picture's scene: one colour over the left half, another over the right half.
fn halves(width: f64, height: f64, left: Color, right: Color) -> VectorScene {
    let mut scene = VectorScene::new();
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(left.to_peniko(1.0)), None, &Rect::new(0.0, 0.0, width / 2.0, height));
    scene.fill(Fill::NonZero, Affine::IDENTITY, &Brush::Solid(right.to_peniko(1.0)), None, &Rect::new(width / 2.0, 0.0, width, height));
    scene
}

#[test]
fn two_pictures_and_the_drawing_that_shows_them_render_in_one_encoder() {
    let Some(mut p) = support::proof() else { return };
    let (w, h) = (200u32, 100u32);
    let a = PictureTarget::new(40, 20).unwrap();
    let b = PictureTarget::new(30, 30).unwrap();
    let mut s = DrawingSession::new(DrawingSessionOptions { calibration_size: (w, h), layer_opacity: 255, ..DrawingSessionOptions::default() });
    s.add_layer("Show", Color::WHITE);
    s.draw_shape(ImageShape::from_picture_target(&a, RectangleF::new(0.0, 0.0, 100.0, 100.0), ImageSampling::Nearest).unwrap());
    s.draw_shape(ImageShape::from_picture_target(&b, RectangleF::new(100.0, 0.0, 100.0, 100.0), ImageSampling::Nearest).unwrap());
    let mut shown = VectorScene::new();
    s.render(&mut shown, w, h);
    let mut encoder = p.gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("one encoder") });
    p.clear(&mut encoder, w, h, [0.0; 4]);
    let gpu = p.gpu.clone();
    p.renderer.render_picture(&gpu, &mut encoder, &a, &halves(40.0, 20.0, Color::from_rgb(255, 0, 0), Color::from_rgb(0, 255, 0)));
    p.renderer.render_picture(&gpu, &mut encoder, &b, &halves(30.0, 30.0, Color::from_rgb(0, 0, 255), Color::from_rgb(255, 255, 0)));
    let view = p.target(w, h).1.clone();
    p.renderer.render(&gpu, &mut encoder, &view, w, h, &shown);
    gpu.queue().submit([encoder.finish()]);
    p.renderer.encoder_submitted();
    gpu.wait_idle().unwrap();
    p.check_errors();
    let rgba = p.read();
    std::fs::write(support::proof_dir().join("picture-targets-one-encoder.png"), support::png::encode_rgba(w, h, &rgba)).expect("the PNG can be written");
    let px = |x: u32, y: u32| { let o = ((y * w + x) * 4) as usize; [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]] };
    assert_eq!(px(25, 50), [255, 0, 0, 255], "picture A's left half");
    assert_eq!(px(75, 50), [0, 255, 0, 255], "picture A's right half");
    assert_eq!(px(125, 50), [0, 0, 255, 255], "picture B's left half");
    assert_eq!(px(175, 50), [255, 255, 0, 255], "picture B's right half");
}
