//! Host tests of the order in which a session composites its layers during a layer transition:
//! the incoming layer is drawn over the outgoing one whichever of the two is higher in the layer
//! list (an incoming layer below the outgoing one is composited right after it; layers above both
//! stay on top), and nothing changes without a transition or in the usual order. The pixel a
//! frame shows is worked out from the recorded scene with the composite's own formulas (the
//! renderer's transition pass, `transition_colour` in effects.wgsl) on opaque full-frame layers.

use crate::color::Color;
use crate::drawing_session::DrawingSession;
use crate::drawing_session_options::DrawingSessionOptions;
use crate::planes::{DrawingTransition, DrawingTransitionDirection};
use crate::rendering::{SceneItem as Item, VectorScene};
use crate::shapes::{RectangleShape, RectangleShapeOptions};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// A session of 100 x 100 drawing units with opaque layers, each one rectangle over the whole
/// frame in the layer's colour, listed bottom to top.
fn session(layers: &[(&str, Color)]) -> DrawingSession {
    let mut s = DrawingSession::new(DrawingSessionOptions { calibration_size: (100, 100), layer_opacity: 255, ..DrawingSessionOptions::default() });
    for (name, color) in layers {
        s.add_layer(name, *color).add_shape(RectangleShape::new(0.0, 0.0, 100.0, 100.0, RectangleShapeOptions { is_filled: true, ..Default::default() }).unwrap());
    }
    s
}

fn record(s: &DrawingSession) -> VectorScene {
    let mut scene = VectorScene::new();
    s.render(&mut scene, 100, 100);
    scene
}

/// The solid colour of every recorded fill, in drawing order.
fn fill_colors(scene: &VectorScene) -> Vec<[f32; 4]> {
    scene
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Fill { brush, .. } => match &scene.brushes[*brush as usize] {
                peniko::Brush::Solid(c) => Some(c.components),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The premultiplied colour of a pixel every fill covers: each group composited source-over at
/// its alpha, a group with a transition's pass weighed (dissolve) or mixed with its colour (fade
/// through a colour) as the renderer's pass does.
fn pixel(scene: &VectorScene) -> [f32; 4] {
    // Each open group: its colour so far, its alpha and its transition (kind, fraction, colour).
    let mut stack: Vec<([f32; 4], f32, Option<(u32, f32, [f32; 4])>)> = vec![([0.0; 4], 1.0, None)];
    for item in &scene.items {
        match item {
            Item::PushLayer { alpha, .. } => stack.push(([0.0; 4], *alpha, None)),
            Item::PushClip { .. } => stack.push(([0.0; 4], 1.0, None)),
            Item::PushEffects { params, alpha } => {
                let pass = params.frame.map(|f| ((f.flags >> 8) & 15, f.transition[0], f.transition_color)).filter(|p| p.0 != 0);
                stack.push(([0.0; 4], *alpha, pass));
            }
            Item::Fill { brush, .. } => {
                let c = match &scene.brushes[*brush as usize] {
                    peniko::Brush::Solid(c) => c.components,
                    _ => panic!("the test draws solid fills only"),
                };
                let top = stack.last_mut().unwrap();
                top.0 = over([c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]], top.0);
            }
            Item::Pop => {
                let (c, alpha, pass) = stack.pop().unwrap();
                let c = match pass {
                    Some((1, f, _)) => scale(c, f),
                    Some((5, f, colour)) if f < 0.5 => scale(colour, 2.0 * f),
                    Some((5, f, colour)) => add(scale(c, 2.0 * f - 1.0), scale(colour, 2.0 - 2.0 * f)),
                    _ => c,
                };
                let top = stack.last_mut().unwrap();
                top.0 = over(scale(c, alpha), top.0);
            }
            _ => panic!("the test records fills and groups only"),
        }
    }
    assert_eq!(stack.len(), 1, "every group is closed");
    stack[0].0
}

fn over(source: [f32; 4], destination: [f32; 4]) -> [f32; 4] {
    add(source, scale(destination, 1.0 - source[3]))
}

fn scale(c: [f32; 4], k: f32) -> [f32; 4] {
    c.map(|v| v * k)
}

fn add(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

fn assert_near(actual: [f32; 4], expected: [f32; 4], what: &str) {
    assert!(actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 1e-4), "{what}: {actual:?}, expected {expected:?}");
}

#[test]
fn a_dissolve_to_a_lower_layer_shows_the_outgoing_layer_at_0_and_only_the_incoming_layer_at_1() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("B", Color::from_rgb(0, 255, 0))]);
    //Act
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 0.0).unwrap();
    let at_0 = pixel(&record(&s));
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 1.0).unwrap();
    let at_1_scene = record(&s);
    let at_1 = pixel(&at_1_scene);
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 0.25).unwrap();
    let at_quarter = pixel(&record(&s));
    //Assert
    assert_near(at_0, GREEN, "fraction 0: only the outgoing layer");
    assert_near(at_1, RED, "fraction 1: only the incoming layer");
    assert_near(at_quarter, [0.25, 0.75, 0.0, 1.0], "fraction 0.25: a quarter of the incoming layer over the outgoing one");
    assert_eq!(fill_colors(&at_1_scene), vec![GREEN, RED], "the incoming layer is composited after the outgoing one");
}

#[test]
fn a_fade_through_a_colour_to_a_lower_layer_shows_the_colour_at_the_middle_and_the_incoming_layer_at_the_end() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("B", Color::from_rgb(0, 255, 0))]);
    let fade = DrawingTransition::fade_through_color(Color::WHITE);
    //Act
    s.set_layer_transition("B", "A", fade, 0.5).unwrap();
    let middle = pixel(&record(&s));
    s.set_layer_transition("B", "A", fade, 1.0).unwrap();
    let end = pixel(&record(&s));
    //Assert
    assert_near(middle, WHITE, "fraction 0.5: only the colour");
    assert_near(end, RED, "fraction 1: only the incoming layer");
}

#[test]
fn a_layer_above_both_layers_of_a_transition_to_a_lower_layer_stays_on_top() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("B", Color::from_rgb(0, 255, 0)), ("C", Color::from_rgb(0, 0, 255))]);
    s.get_layer_mut("C").unwrap().set_opacity(0.5);
    let half = 128.0 / 255.0;
    //Act
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 1.0).unwrap();
    let scene = record(&s);
    //Assert
    assert_eq!(fill_colors(&scene), vec![GREEN, RED, BLUE], "outgoing, then incoming, then the layer above both");
    assert_near(pixel(&scene), [1.0 - half, 0.0, half, 1.0], "the half-opaque top layer over the incoming layer");
}

#[test]
fn a_layer_between_the_two_layers_of_a_transition_to_a_lower_layer_is_drawn_under_both() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("M", Color::from_rgb(0, 0, 255)), ("B", Color::from_rgb(0, 255, 0)), ("C", Color::WHITE)]);
    //Act
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 0.5).unwrap();
    let scene = record(&s);
    //Assert
    assert_eq!(fill_colors(&scene), vec![BLUE, GREEN, RED, WHITE]);
}

#[test]
fn the_usual_order_and_no_transition_composite_the_layers_in_the_listed_order() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("B", Color::from_rgb(0, 255, 0)), ("C", Color::from_rgb(0, 0, 255))]);
    //Act
    let none = fill_colors(&record(&s));
    s.set_layer_transition("A", "B", DrawingTransition::dissolve(), 1.0).unwrap();
    let usual = record(&s);
    s.set_layer_transition("B", "A", DrawingTransition::dissolve(), 1.0).unwrap();
    s.clear_layer_transition();
    let cleared = fill_colors(&record(&s));
    //Assert
    assert_eq!(none, vec![RED, GREEN, BLUE]);
    assert_eq!(fill_colors(&usual), vec![RED, GREEN, BLUE]);
    assert_eq!(cleared, vec![RED, GREEN, BLUE]);
}

#[test]
fn a_slide_to_a_lower_layer_moves_the_incoming_layer_in_over_the_outgoing_one() {
    //Arrange
    let mut s = session(&[("A", Color::from_rgb(255, 0, 0)), ("B", Color::from_rgb(0, 255, 0))]);
    //Act
    s.set_layer_transition("B", "A", DrawingTransition::slide(DrawingTransitionDirection::Right), 1.0).unwrap();
    let scene = record(&s);
    //Assert
    assert_eq!(fill_colors(&scene), vec![GREEN, RED]);
    assert_near(pixel(&scene), RED, "fraction 1: the incoming layer has slid in over the outgoing one");
}
