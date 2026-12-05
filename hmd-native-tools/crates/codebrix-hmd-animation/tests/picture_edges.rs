//! GPU PROOF OF THE PICTURE EDGES: a picture with STRAIGHT alpha whose transparent texels still
//! carry a colour (here a border of fully transparent pure red around an opaque white square, as
//! picture editors save it) is drawn scaled up and turned, smoothly sampled, as an image and as a
//! sprite. Its smooth sampling must mix the four texels around a point PREMULTIPLIED (the C#
//! library's bilinear picture sampling): a transparent texel then adds nothing, and the edge of the
//! white square fades through grey over the black background. Mixing the straight values first
//! (what the hardware filter does with a straight texture) gives the transparent texels' red half
//! the weight of the edge, which shows as a red fringe. So every pixel of the render must be grey:
//! its red may not exceed its green or blue beyond rounding. Skipped (with SKIPPED printed) on a
//! machine without a Vulkan adapter.

mod support;

use codebrix_hmd_animation::images::{ImageSource, SpriteSheet};
use codebrix_hmd_animation::models::{DrawingTransform, DrawingTransformOptions};
use codebrix_hmd_animation::shapes::{ImageShapeOptions, SpriteShapeOptions};
use codebrix_hmd_animation::vr::description::*;
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_animation::{Color, PointF, RectangleF};

const W: u32 = 800;
const H: u32 = 400;

/// 16 x 16: a 4-texel border of (255, 0, 0, 0) around an opaque white 8 x 8 square.
fn bordered_picture() -> ImageSource {
    let rgba: Vec<u8> = (0..16u32 * 16)
        .flat_map(|i| {
            let (x, y) = (i % 16, i / 16);
            if (4..12).contains(&x) && (4..12).contains(&y) { [255, 255, 255, 255] } else { [255, 0, 0, 0] }
        })
        .collect();
    ImageSource::from_rgba(&rgba, 16, 16).unwrap()
}

fn turned(center: PointF, degrees: f32) -> DrawingTransform {
    DrawingTransform::new(PointF::new(0.0, 0.0), DrawingTransformOptions { rotation: degrees, anchor: center, ..DrawingTransformOptions::default() }).unwrap()
}

fn description() -> DrawingDescription {
    let mut layer = LayerDescription::new("pictures", Color::WHITE);
    let mut image = ElementDescription::new(ElementKind::Image { image: 0, destination: RectangleF::new(60.0, 40.0, 320.0, 320.0), options: ImageShapeOptions::default() });
    image.transform = turned(PointF::new(220.0, 200.0), 27.0);
    layer.elements.push(image);
    let mut sprite = ElementDescription::new(ElementKind::Sprite { sheet: 0, destination: RectangleF::new(470.0, 90.0, 220.0, 220.0), options: SpriteShapeOptions::default() });
    sprite.transform = turned(PointF::new(580.0, 200.0), -38.0);
    layer.elements.push(sprite);
    DrawingDescription { calibration_size: (W, H), background: Color::from_rgb(0, 0, 0), layer_opacity: 255, layers: vec![layer], ..DrawingDescription::default() }
}

#[test]
fn a_straight_picture_scaled_and_turned_has_no_coloured_fringe() {
    let Some(p) = support::proof() else { return };
    let fonts = FontSet::new();
    let picture = bordered_picture();
    let resources = DrawingResources { images: vec![picture.clone()], sprite_sheets: vec![SpriteSheet::from_grid(&picture, 1, 1, 1).unwrap()], ..DrawingResources::default() };
    let mut drawing = Drawing::new(&description(), &resources, &fonts).unwrap();
    let rgba = drawing.export_pixels(&p.gpu, W, H).unwrap();
    std::fs::write(support::proof_dir().join("picture-straight-alpha-edges.png"), support::png::encode_rgba(W, H, &rgba)).expect("the PNG can be written");
    let (mut worst, mut at, mut edge_pixels) = (0i32, (0u32, 0u32), [0usize; 2]);
    for y in 0..H {
        for x in 0..W {
            let o = ((y * W + x) * 4) as usize;
            let (r, g, b) = (rgba[o] as i32, rgba[o + 1] as i32, rgba[o + 2] as i32);
            let tint = r - g.min(b);
            if tint > worst {
                (worst, at) = (tint, (x, y));
            }
            // Pixels between the black background and the white square (the faded edge).
            if (12..244).contains(&g) {
                edge_pixels[(x >= W / 2) as usize] += 1;
            }
        }
    }
    // Both pictures were drawn with a soft edge (so the test looks where the fringe would be).
    assert!(edge_pixels[0] > 200 && edge_pixels[1] > 200, "faded edge pixels (image, sprite): {edge_pixels:?}");
    assert!(worst <= 2, "a red fringe: red exceeds green/blue by {worst} at {at:?} (straight values were mixed before premultiplying)");
    // The square's middle is white, the corners outside black.
    let px = |x: u32, y: u32| { let o = ((y * W + x) * 4) as usize; [rgba[o], rgba[o + 1], rgba[o + 2]] };
    assert_eq!(px(220, 200), [255, 255, 255]);
    assert_eq!(px(5, 5), [0, 0, 0]);
}
