//! GPU PROOF OF THE GROUP CLEAR: a translucent layer is drawn into an intermediate target (four
//! samples a pixel) that the layers before it used too; before the layer draws, the part of the
//! target it will composite is cleared by a quad. That quad must cover WHOLE pixels: a quad with
//! fractional edges (the content's bounds) clears only the samples it covers, the resolved edge
//! pixels keep part of the previous layer's picture, and the composite paints that as a one-pixel
//! line along the top, bottom, left and right of the layer's content. The drawing below has the
//! layer's content bounds on fractional coordinates with nothing drawn along them, over a lower
//! layer of one flat colour, so every pixel on those edges must equal the plain composite of the
//! lower layer. Skipped (with SKIPPED printed) on a machine without a Vulkan adapter.

mod support;

use codebrix_hmd_animation::shapes::{RectangleShapeOptions, ShapeOptions};
use codebrix_hmd_animation::vr::description::*;
use codebrix_hmd_animation::vr::{Drawing, FontSet};
use codebrix_hmd_animation::{Color, PointF, RectangleF};

const W: u32 = 1280;
const H: u32 = 720;

fn circle(x: f32, y: f32, r: f32, color: Color) -> ElementDescription {
    ElementDescription::new(ElementKind::Circle { center: PointF::new(x, y), radius: r, options: ShapeOptions { is_filled: true, color: Some(color), stroke_thickness: 1.0 }, fill: None })
}

/// Two translucent layers (the managed side's default layer opacity): a flat blue frame (and a disc
/// at the bottom), then two small discs far apart, so the second layer's content bounds - about
/// (170.2, 170.1) to (1030.8, 530.9) - cross empty space.
fn description() -> DrawingDescription {
    let blue = Color::from_rgb(40, 80, 160);
    let mut lower = LayerDescription::new("lower", blue);
    lower.elements.push(ElementDescription::new(ElementKind::Rectangle {
        rect: RectangleF::new(0.0, 0.0, W as f32, H as f32),
        options: RectangleShapeOptions { is_filled: true, color: Some(blue), corner_radius: 0.0, stroke_thickness: 1.0 },
        fill: None,
    }));
    // A second element, so the layer is drawn as a group into the intermediate target (a layer of
    // one element is drawn straight onto the frame with the layer's opacity).
    lower.elements.push(circle(640.0, 640.0, 40.0, Color::from_rgb(250, 220, 120)));
    let mut upper = LayerDescription::new("upper", Color::from_rgb(255, 255, 255));
    upper.elements.push(circle(200.4, 200.3, 30.2, Color::from_rgb(230, 60, 60)));
    upper.elements.push(circle(1000.6, 500.7, 30.2, Color::from_rgb(230, 60, 60)));
    DrawingDescription { calibration_size: (W, H), background: Color::from_rgb(10, 10, 10), layer_opacity: 100, layers: vec![lower, upper], ..DrawingDescription::default() }
}

fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let o = ((y * W + x) * 4) as usize;
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

#[test]
fn a_translucent_layer_leaves_no_line_along_its_content_bounds() {
    let Some(p) = support::proof() else { return };
    let fonts = FontSet::new();
    let mut drawing = Drawing::new(&description(), &DrawingResources::default(), &fonts).unwrap();
    let rgba = drawing.export_pixels(&p.gpu, W, H).unwrap();
    let plain = pixel(&rgba, 600, 100);
    let mut lines = Vec::new();
    // The rows and columns of the content's edges (and their neighbours), where nothing is drawn.
    for y in [169, 170, 171, 529, 530, 531] {
        for x in (300..900).step_by(25) {
            if pixel(&rgba, x, y) != plain {
                lines.push(format!("({x}, {y}) {:?}", pixel(&rgba, x, y)));
            }
        }
    }
    for x in [169, 170, 171, 1029, 1030, 1031] {
        for y in (240..460).step_by(20) {
            if pixel(&rgba, x, y) != plain {
                lines.push(format!("({x}, {y}) {:?}", pixel(&rgba, x, y)));
            }
        }
    }
    std::fs::write(support::proof_dir().join("layer-clear-whole-pixels.png"), support::png::encode_rgba(W, H, &rgba)).expect("the PNG can be written");
    assert!(lines.is_empty(), "the layer's edges differ from the plain composite {plain:?} at {} places: {:?}", lines.len(), &lines[..lines.len().min(8)]);
    // The discs themselves are drawn (the layer did composite).
    assert_ne!(pixel(&rgba, 200, 200), plain);
}
