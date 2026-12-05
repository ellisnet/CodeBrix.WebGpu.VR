//! Host tests: precompositions that hold themselves (directly or through other precompositions).
//!
//! velato renders a precomposition layer by rendering its asset's layers, with no guard: a
//! precomposition that holds itself is entered again for ever. Every test here is BOUNDED, so a
//! regression fails instead of hanging the suite: the documents' precomposition layers start one
//! frame early ("st" -1, so each level is one frame later) and end at frame 60, which limits
//! velato's recursion to 60 levels (no stack overflow), while two layers holding the same
//! precomposition double the work at every level; [`visits`] stops velato after a fixed number of
//! layers. The one document whose cycle is NOT limited by time is checked structurally first.

use std::collections::HashSet;
use std::panic::AssertUnwindSafe;

use kurbo::{Affine, Point, Shape};
use serde_json::{json, Value};
use velato::model::{fixed, Content, ImageAsset};
use velato::RenderSink;

use crate::color::Color;
use crate::lottie::test_support::*;
use crate::lottie::*;

/// More layer visits than any document here needs once its cycles are cut.
const LIMIT: usize = 100_000;

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const GREEN: [f64; 3] = [0.0, 1.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];

fn transform(x: f64) -> Value {
    json!({ "a": { "a": 0, "k": [0, 0] }, "p": { "a": 0, "k": [x, 0] }, "s": { "a": 0, "k": [100, 100] }, "r": { "a": 0, "k": 0 }, "o": { "a": 0, "k": 100 } })
}

/// A shape layer: a 10 x 10 square filled with `rgb`.
fn square(ind: u64, name: &str, rgb: [f64; 3]) -> Value {
    json!({ "ddd": 0, "ty": 4, "ind": ind, "nm": name, "ip": 0, "op": 1000, "st": 0, "sr": 1, "ks": transform(0.0),
        "shapes": [
            { "ty": "rc", "p": { "a": 0, "k": [5, 5] }, "s": { "a": 0, "k": [10, 10] }, "r": { "a": 0, "k": 0 } },
            { "ty": "fl", "c": { "a": 0, "k": [rgb[0], rgb[1], rgb[2], 1] }, "o": { "a": 0, "k": 100 }, "r": 1 }
        ] })
}

/// A precomposition layer, at `x`, that starts one frame early and ends at frame 60 (see the
/// module comment).
fn precomp(ind: u64, name: &str, ref_id: &str, x: f64) -> Value {
    json!({ "ddd": 0, "ty": 0, "ind": ind, "nm": name, "refId": ref_id, "w": 100, "h": 100, "ip": 0, "op": 60, "st": -1, "sr": 1, "ks": transform(x) })
}

/// A document of 100 x 100 at 10 frames a second, frames 0 to 40.
fn document(assets: Vec<(&str, Vec<Value>)>, layers: Vec<Value>) -> String {
    let assets: Vec<Value> = assets.into_iter().map(|(id, layers)| json!({ "id": id, "w": 100, "h": 100, "layers": layers })).collect();
    json!({ "v": "5.7.0", "nm": "cycles", "fr": 10, "ip": 0, "op": 40, "w": 100, "h": 100, "ddd": 0, "assets": assets, "layers": layers }).to_string()
}

/// A holds itself twice.
fn self_holding() -> String {
    document(vec![("A", vec![square(1, "red", RED), precomp(2, "again", "A", 0.0), precomp(3, "and again", "A", 0.0)])], vec![precomp(1, "a", "A", 0.0)])
}

/// A holds B, which holds A twice.
fn two_step() -> String {
    document(
        vec![
            ("A", vec![square(1, "red", RED), precomp(2, "b", "B", 0.0)]),
            ("B", vec![square(1, "green", GREEN), precomp(2, "a", "A", 0.0), precomp(3, "a again", "A", 0.0)]),
        ],
        vec![precomp(1, "a", "A", 0.0)],
    )
}

/// A holds B, B holds C, C holds A twice.
fn three_step() -> String {
    document(
        vec![
            ("A", vec![square(1, "red", RED), precomp(2, "b", "B", 0.0)]),
            ("B", vec![square(1, "green", GREEN), precomp(2, "c", "C", 0.0)]),
            ("C", vec![square(1, "blue", BLUE), precomp(2, "a", "A", 0.0), precomp(3, "a again", "A", 0.0)]),
        ],
        vec![precomp(1, "a", "A", 0.0)],
    )
}

/// Counts velato's layer visits and draws; stops velato (a panic, caught by [`visits`]) after
/// [`LIMIT`] layers.
#[derive(Default)]
struct CountingSink {
    layers: usize,
    draws: usize,
}

impl RenderSink for CountingSink {
    fn push_layer(&mut self, _blend: impl Into<peniko::BlendMode>, _alpha: f32, _transform: Affine, _shape: &impl Shape) {}

    fn push_clip_layer(&mut self, _transform: Affine, _shape: &impl Shape) {}

    fn pop_layer(&mut self) {}

    fn draw(&mut self, _stroke: Option<&fixed::Stroke>, _transform: Affine, _brush: &fixed::Brush, _shape: &impl Shape) {
        self.draws += 1;
    }

    fn draw_image(&mut self, _image: &ImageAsset, _transform: Affine, _alpha: f64) {
        self.draws += 1;
    }

    fn begin_layer_group(&mut self, _name: &str, _index: usize) {
        self.layers += 1;
        if self.layers > LIMIT {
            panic!("more than {LIMIT} layer visits: stopped");
        }
    }
}

/// velato's layer visits and draws for frame 0, or None when it visits more than [`LIMIT`] layers.
fn visits(composition: &velato::Composition) -> Option<(usize, usize)> {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let mut sink = CountingSink::default();
        velato::Renderer::new().append(composition, 0.0, Affine::IDENTITY, 1.0, &mut sink);
        (sink.layers, sink.draws)
    }))
    .ok()
}

/// True when a precomposition of the composition holds itself, directly or through others.
fn has_precomp_cycle(composition: &velato::Composition) -> bool {
    fn holds(composition: &velato::Composition, id: &str, path: &mut Vec<String>, done: &mut HashSet<String>) -> bool {
        if path.iter().any(|p| p == id) {
            return true;
        }
        if done.contains(id) {
            return false;
        }
        let Some(layers) = composition.assets.get(id) else { return false };
        path.push(id.to_string());
        for layer in layers {
            if let Content::Instance { name, .. } = &layer.content {
                if holds(composition, name, path, done) {
                    return true;
                }
            }
        }
        path.pop();
        done.insert(id.to_string());
        false
    }
    let mut done = HashSet::new();
    composition.assets.keys().any(|id| holds(composition, id, &mut Vec::new(), &mut done))
}

/// The fills' colours, in drawing order.
fn fill_colours(lottie: &DrawingLottie) -> Vec<Color> {
    let list = lottie.draw_list(0.0, Affine::IDENTITY, 1.0, false);
    draws(&list)
        .into_iter()
        .map(|c| match c {
            LottieDrawCommand::Fill { paint: LottiePaint::Solid(colour), .. } => *colour,
            other => panic!("only solid fills expected: {other:?}"),
        })
        .collect()
}

fn red() -> Color {
    Color::from_rgb(255, 0, 0)
}

fn green() -> Color {
    Color::from_rgb(0, 255, 0)
}

fn blue() -> Color {
    Color::from_rgb(0, 0, 255)
}

#[test]
fn velato_alone_enters_a_precomposition_that_holds_itself_without_bound() {
    for doc in [self_holding(), two_step(), three_step()] {
        //Arrange
        let raw = velato::Composition::from_slice(doc.as_bytes()).expect("velato reads the document");
        //Act
        let counted = visits(&raw);
        //Assert - two layers holding the cycle double the work at every level (or every second or third) of 60
        assert!(has_precomp_cycle(&raw), "{doc}");
        assert_eq!(counted, None, "velato alone stops by itself on {doc}");
    }
}

#[test]
fn a_precomposition_that_holds_itself_draws_its_content_once() {
    //Arrange
    let lottie = load(&self_holding());
    //Act
    let counted = visits(lottie.composition());
    //Assert - the top layer, A's three layers; A not entered again
    assert!(!has_precomp_cycle(lottie.composition()));
    assert_eq!(counted, Some((4, 1)));
    assert_eq!(fill_colours(&lottie), vec![red()]);
    assert!(has(&lottie, DrawingLottieWarningKind::PrecompositionCycleCut), "{:?}", lottie.report());
}

#[test]
fn a_two_step_precomposition_cycle_draws_each_precomposition_once() {
    //Arrange
    let lottie = load(&two_step());
    //Act
    let counted = visits(lottie.composition());
    //Assert - A's layers are drawn last to first: B (green, A not entered again twice), then red
    assert!(!has_precomp_cycle(lottie.composition()));
    assert_eq!(counted, Some((6, 2)));
    assert_eq!(fill_colours(&lottie), vec![green(), red()]);
    assert!(has(&lottie, DrawingLottieWarningKind::PrecompositionCycleCut), "{:?}", lottie.report());
}

#[test]
fn a_three_step_precomposition_cycle_draws_each_precomposition_once() {
    //Arrange
    let lottie = load(&three_step());
    //Act
    let counted = visits(lottie.composition());
    //Assert
    assert!(!has_precomp_cycle(lottie.composition()));
    assert_eq!(counted, Some((8, 3)));
    assert_eq!(fill_colours(&lottie), vec![blue(), green(), red()]);
    assert!(has(&lottie, DrawingLottieWarningKind::PrecompositionCycleCut), "{:?}", lottie.report());
}

#[test]
fn a_cycle_entered_at_two_points_draws_the_whole_cycle_from_each() {
    //Arrange - A holds B and B holds A; the top layers enter at B (drawn first) and at A
    let doc = document(
        vec![("A", vec![square(1, "red", RED), precomp(2, "b", "B", 0.0)]), ("B", vec![square(1, "green", GREEN), precomp(2, "a", "A", 0.0)])],
        vec![precomp(1, "a", "A", 0.0), precomp(2, "b", "B", 50.0)],
    );
    let lottie = load(&doc);
    //Act
    let colours = fill_colours(&lottie);
    //Assert - from B: A (B not entered again) then green; from A: B (A not entered again) then red
    assert!(!has_precomp_cycle(lottie.composition()));
    assert_eq!(colours, vec![red(), green(), green(), red()]);
}

#[test]
fn a_precomposition_that_holds_itself_at_its_own_time_draws_once_without_deep_recursion() {
    //Arrange - "st" 0 and no out point in reach: velato alone would recurse until the stack overflows,
    // so the composition is checked for a cycle BEFORE anything is drawn
    let again = json!({ "ddd": 0, "ty": 0, "ind": 2, "nm": "again", "refId": "A", "w": 100, "h": 100, "ip": 0, "op": 1000, "st": 0, "sr": 1, "ks": transform(0.0) });
    let doc = document(vec![("A", vec![square(1, "red", RED), again.clone()])], vec![again]);
    let lottie = load(&doc);
    //Act
    let cyclic = has_precomp_cycle(lottie.composition());
    //Assert
    assert!(!cyclic);
    assert_eq!(visits(lottie.composition()), Some((3, 1)));
    assert_eq!(fill_colours(&lottie), vec![red()]);
}

#[test]
fn a_valid_document_that_uses_a_precomposition_several_times_draws_every_use_unchanged() {
    //Arrange - the top layers hold "leaf" at x 0 and "pair" at x 50; "pair" holds "leaf" at x 0 and 20
    let doc = document(
        vec![("leaf", vec![square(1, "blue", BLUE)]), ("pair", vec![precomp(1, "first", "leaf", 0.0), precomp(2, "second", "leaf", 20.0)])],
        vec![precomp(1, "leaf", "leaf", 0.0), precomp(2, "pair", "pair", 50.0)],
    );
    let raw = velato::Composition::from_slice(doc.as_bytes()).expect("velato reads the document");
    let lottie = load(&doc);
    //Act
    let list = lottie.draw_list(0.0, Affine::IDENTITY, 1.0, false);
    //Assert - three squares, drawn last layer first; nothing reported, no asset added
    let xs: Vec<f64> = draws(&list).into_iter().map(|c| (transform_of(c) * Point::ORIGIN).x).collect();
    assert_eq!(xs, vec![70.0, 50.0, 0.0]);
    assert!(lottie.report().is_empty(), "{:?}", lottie.report());
    assert_eq!(lottie.composition().assets.len(), 2);
    assert_eq!(visits(lottie.composition()), visits(&raw));
    assert_eq!(visits(lottie.composition()), Some((7, 3)));
}

#[test]
fn precompositions_that_all_hold_each_other_need_a_limited_number_of_copies() {
    //Arrange - twelve precompositions, each holding every other one: drawing them as the rule says
    // would need thousands of copies
    let ids: Vec<String> = (0..12).map(|i| format!("P{i}")).collect();
    let assets: Vec<(&str, Vec<Value>)> = ids
        .iter()
        .map(|id| {
            let mut layers = vec![square(1, id, RED)];
            layers.extend(ids.iter().filter(|other| *other != id).enumerate().map(|(k, other)| precomp(k as u64 + 2, other, other, 0.0)));
            (id.as_str(), layers)
        })
        .collect();
    let doc = document(assets, vec![precomp(1, "p0", "P0", 0.0)]);
    //Act
    let lottie = load(&doc);
    //Assert - no cycle left, at most the limit of copies, the limit reported
    assert!(!has_precomp_cycle(lottie.composition()));
    assert!(lottie.composition().assets.len() <= 12 + crate::lottie::precomp_cycles::MAX_COPIES);
    assert!(lottie.report().iter().any(|line| line.contains("more than 256 copies")), "{:?}", lottie.report());
}
