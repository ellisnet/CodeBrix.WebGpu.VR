//! The crate's own drawing of the Lottie features velato reads past (crate-internal): stroke
//! DASHES, the EVEN-ODD fill rule, a gradient's own OPACITY (`o`) and its opacity STOPS, and an
//! animated SPLIT POSITION (separate X and Y) on a shape group's transform.
//!
//! velato is used as it is (it is vendored unchanged). Its runtime model - the `Composition`'s
//! layers and shapes - is PUBLIC with public fields, and its renderer evaluates that model at the
//! frame each layer is drawn at (a precomposition's own time included). So the crate reads these
//! features from the document's JSON itself, beside velato, and after velato has built its model
//! it changes that model with velato's own public types:
//!
//! - a gradient's `o` becomes the draw's opacity (velato fixes it at 100);
//! - an animated split position becomes velato's own split position value
//!   (`Position::SplitValues`, which velato already evaluates for layer transforms; its importer
//!   only refuses it on a shape group's transform, so the document gets a placeholder there first);
//! - a draw velato cannot express - a dashed stroke, an even-odd fill, a gradient with opacity
//!   stops - is MARKED: its stroke is replaced by a marker stroke that velato evaluates and hands to
//!   the recording sink unchanged. The marker's miter limit names the draw (`-1 - index` into
//!   the crate's table of such draws: no real stroke has a negative miter limit, the pass over the
//!   JSON makes sure of it) and its width is an animated value that equals the frame, so the sink
//!   learns the frame velato drew the draw at, in the draw's own time. The sink then builds the
//!   real command from the table: the real stroke (velato's own model, evaluated at that frame)
//!   with its dashes, or a fill with its rule, and a gradient's stops evaluated and merged there.
//!
//! The JSON and the model are walked side by side: velato keeps the layers one for one and turns
//! the shape items into its shapes in order, leaving out what it does not draw (an empty group, a
//! transform item, a hidden repeater). When the two walks do not agree for a layer, nothing of
//! that layer is changed and its features are reported as not drawn (no such document is known).

use std::sync::Arc;

use kurbo::{Affine, BezPath};
use peniko::color::Srgb;
use serde_json::{json, Map, Value as Json};
use velato::model::{animated, Animated, Brush, Content, EasingHandle, GroupTransform, Layer, Shape, Time, Transform, Value};

use crate::color::Color;
use crate::lottie::document_check::layer_label;
use crate::lottie::drawing_lottie_warning::{DrawingLottieWarningKind as K, WarningList};
use crate::lottie::lottie_draw_command::LottieDrawCommand;
use crate::lottie::lottie_fill_rule::LottieFillRule;
use crate::lottie::lottie_paint::{LottieGradientStop, LottieLinearGradient, LottiePaint, LottieRadialGradient};
use crate::lottie::recording_sink::{channel, to_paint, to_stroke};

/// The frames the frame-carrying width covers (beyond them it holds its end values): far more
/// than any document's frames, and small enough that the value is exact to about 1e-8 frames.
const FRAME_SPAN: f64 = 1.0e7;

/// A draw the sink builds from the crate's own reading of the document (see the module notes).
#[derive(Clone, Debug)]
pub(crate) struct SpecialDraw {
    /// The fill rule (fills only).
    rule: LottieFillRule,
    /// velato's own model of the real stroke (None: the draw is a fill).
    stroke: Option<velato::model::Stroke>,
    /// The dashes of a stroke.
    dashes: Option<DashModel>,
    /// A gradient's colour and opacity stops, evaluated per frame.
    gradient: Option<GradientModel>,
}

/// A stroke's dash items: the dash and gap lengths in order and the offset.
#[derive(Clone, Debug)]
pub(crate) struct DashModel {
    lengths: Vec<Value<f64>>,
    offset: Value<f64>,
}

impl DashModel {
    /// The pattern and offset at `frame`, as Lottie players draw them: an odd count repeated
    /// once; None (a solid stroke) when a length is negative or not finite, or all are 0.
    pub(crate) fn evaluate(&self, frame: f64) -> Option<(Vec<f64>, f64)> {
        let n = self.lengths.len();
        if n == 0 {
            return None;
        }
        let count = if n.is_multiple_of(2) { n } else { n * 2 };
        let mut pattern = Vec::with_capacity(count);
        for i in 0..count {
            let v = self.lengths[i % n].evaluate(frame);
            if !v.is_finite() || v < 0.0 {
                return None;
            }
            pattern.push(v);
        }
        if pattern.iter().sum::<f64>() <= 0.0 {
            return None;
        }
        let offset = self.offset.evaluate(frame);
        Some((pattern, if offset.is_finite() { offset } else { 0.0 }))
    }
}

/// A gradient's raw colour data (Lottie `g`: `count` colour stops of offset, red, green, blue,
/// then opacity stops of offset, opacity), one value per number, animated as the document says.
#[derive(Clone, Debug)]
pub(crate) struct GradientModel {
    count: usize,
    elements: Vec<Value<f64>>,
}

impl GradientModel {
    /// The stops at `frame`: offset and straight-alpha RGBA (0..1). Colour and opacity are each
    /// interpolated along their own stops (linear, held beyond the ends) and the result has a
    /// stop at every colour stop's and every opacity stop's offset, so the renderer's linear
    /// interpolation between them draws both exactly. Two stops at one offset (a hard edge in
    /// either list) are kept as two.
    pub(crate) fn stops(&self, frame: f64) -> Vec<(f32, [f32; 4])> {
        let raw: Vec<f64> = self.elements.iter().map(|v| v.evaluate(frame)).collect();
        merge_stops(&raw, self.count)
    }
}

/// Merges Lottie's colour and opacity stops (see [`GradientModel::stops`]).
pub(crate) fn merge_stops(raw: &[f64], count: usize) -> Vec<(f32, [f32; 4])> {
    let mut colours: Vec<(f64, [f64; 3])> = raw.as_chunks::<4>().0.iter().take(count).map(|c| (c[0], [c[1], c[2], c[3]])).collect();
    if colours.is_empty() {
        return Vec::new();
    }
    let mut alphas: Vec<(f64, [f64; 1])> = if raw.len() > count * 4 { raw[count * 4..].as_chunks::<2>().0.iter().map(|c| (c[0], [c[1]])).collect() } else { Vec::new() };
    colours.sort_by(|a, b| a.0.total_cmp(&b.0));
    alphas.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut offsets: Vec<f64> = colours.iter().map(|c| c.0).chain(alphas.iter().map(|a| a.0)).collect();
    offsets.sort_by(f64::total_cmp);
    offsets.dedup();
    let mut out = Vec::with_capacity(offsets.len() + 2);
    let stop = |x: f64, c: [f64; 3], a: f64| (x as f32, [c[0].clamp(0.0, 1.0) as f32, c[1].clamp(0.0, 1.0) as f32, c[2].clamp(0.0, 1.0) as f32, a.clamp(0.0, 1.0) as f32]);
    for x in offsets {
        let (cl, cr) = sample(&colours, x);
        let (al, ar) = if alphas.is_empty() { ([1.0], [1.0]) } else { sample(&alphas, x) };
        out.push(stop(x, cl, al[0]));
        if cl != cr || al != ar {
            out.push(stop(x, cr, ar[0]));
        }
    }
    out
}

/// The value of piecewise-linear stops (sorted by offset) at `x`, from the left and from the
/// right (they differ only where several stops share the offset `x`); held beyond the ends.
fn sample<const N: usize>(list: &[(f64, [f64; N])], x: f64) -> ([f64; N], [f64; N]) {
    let lo = list.partition_point(|s| s.0 < x);
    let hi = list.partition_point(|s| s.0 <= x);
    if lo < hi {
        return (list[lo].1, list[hi - 1].1);
    }
    if lo == 0 {
        return (list[0].1, list[0].1);
    }
    if lo == list.len() {
        return (list[lo - 1].1, list[lo - 1].1);
    }
    let (a, b) = (&list[lo - 1], &list[lo]);
    let t = (x - a.0) / (b.0 - a.0);
    let mut v = [0.0; N];
    for (i, item) in v.iter_mut().enumerate() {
        *item = a.1[i] + (b.1[i] - a.1[i]) * t;
    }
    (v, v)
}

impl SpecialDraw {
    /// The command for this draw as velato hands it over at `frame`: `brush` is velato's
    /// evaluated brush (for a gradient: its geometry, and stops of alpha 1 times every opacity
    /// above the draw), `transform` and `path` the draw's.
    pub(crate) fn command(&self, frame: f64, transform: Affine, brush: &peniko::Brush, path: Arc<BezPath>) -> Option<LottieDrawCommand> {
        let (mut paint, opacity) = to_paint(brush)?;
        if let (Some(model), peniko::Brush::Gradient(g)) = (&self.gradient, brush) {
            let multiplier = g.stops.first().map_or(1.0, |s| s.color.to_alpha_color::<Srgb>().components[3]);
            let stops: Vec<LottieGradientStop> = model
                .stops(frame)
                .into_iter()
                .map(|(offset, [r, g, b, a])| LottieGradientStop { offset, color: Color::from_rgba(channel(r), channel(g), channel(b), channel(a * multiplier)) })
                .collect();
            paint = match paint {
                LottiePaint::Linear(l) => LottiePaint::Linear(Arc::new(LottieLinearGradient { start: l.start, end: l.end, stops })),
                LottiePaint::Radial(r) => LottiePaint::Radial(Arc::new(LottieRadialGradient { center: r.center, radius: r.radius, stops })),
                solid => solid,
            };
        }
        match &self.stroke {
            None => Some(LottieDrawCommand::Fill { path, rule: self.rule, transform, paint, opacity }),
            Some(model) => {
                let mut stroke = to_stroke(paint, opacity, &model.evaluate(frame).into_owned());
                if let Some((pattern, offset)) = self.dashes.as_ref().and_then(|d| d.evaluate(frame)) {
                    stroke.dash_array = Some(pattern);
                    stroke.dash_offset = offset;
                }
                Some(LottieDrawCommand::Stroke { path, transform, stroke })
            }
        }
    }
}

/// The marker stroke of the special draw `index` (see the module notes).
fn marker_stroke(index: usize) -> velato::model::Stroke {
    let time = |frame: f64| Time { frame, in_tangent: None, out_tangent: None, hold: false };
    let width = Value::Animated(Animated { times: vec![time(-FRAME_SPAN), time(FRAME_SPAN)], values: vec![-FRAME_SPAN, FRAME_SPAN] });
    velato::model::Stroke::Animated(animated::Stroke { width, join: kurbo::Join::Bevel, miter_limit: Some(-1.0 - index as f64), cap: kurbo::Cap::Butt })
}

/// For a stroke velato hands to the sink: the special draw it marks and the frame it was drawn
/// at, or None for a real stroke.
pub(crate) fn marked(stroke: &kurbo::Stroke) -> Option<(usize, f64)> {
    (stroke.miter_limit <= -1.0 && stroke.miter_limit.is_finite()).then(|| ((-1.0 - stroke.miter_limit).round() as usize, stroke.width))
}

// ---------------------------------------------------------------------------------------------
// Reading the document

/// What the walk over the JSON found, to apply to velato's model.
#[derive(Debug, Default)]
pub(crate) struct FeaturePlan {
    root: Vec<LayerPlan>,
    assets: Vec<(String, Vec<LayerPlan>)>,
}

#[derive(Debug, Default)]
struct LayerPlan {
    /// The layer's shape items as velato turns them into shapes (empty: nothing to change).
    items: Vec<Plan>,
    /// The warnings to raise when the plan cannot be applied.
    warnings: Vec<(K, String)>,
}

#[derive(Debug)]
enum Plan {
    Group(Vec<Plan>, Option<SplitPlan>),
    Geometry,
    Draw(DrawPlan),
    Repeater,
    Trim,
}

#[derive(Debug)]
struct SplitPlan {
    x: Value<f64>,
    y: Value<f64>,
}

#[derive(Debug, Default)]
struct DrawPlan {
    is_stroke: bool,
    is_gradient: bool,
    even_odd: bool,
    dashes: Option<DashModel>,
    opacity: Option<Value<f64>>,
    gradient: Option<GradientModel>,
}

impl DrawPlan {
    fn is_special(&self) -> bool {
        self.even_odd || self.dashes.is_some() || self.gradient.is_some()
    }
}

/// Walks the checked document (after `document_check`, before velato reads it): reads the four
/// features, puts velato's placeholder where an animated split position is on a shape group's
/// transform, and makes every negative miter limit 0 (it draws the same: no miter).
pub(crate) fn collect(root: &mut Json) -> FeaturePlan {
    let mut plan = FeaturePlan::default();
    let Some(map) = root.as_object_mut() else { return plan };
    if let Some(assets) = map.get_mut("assets").and_then(Json::as_array_mut) {
        for asset in assets.iter_mut() {
            let Some(a) = asset.as_object_mut() else { continue };
            let id = a.get("id").and_then(Json::as_str).unwrap_or_default().to_string();
            if let Some(layers) = a.get_mut("layers").and_then(Json::as_array_mut) {
                let layers = collect_layers(layers, Some(&id));
                // velato keeps the last asset of an id.
                plan.assets.retain(|(other, _)| *other != id);
                plan.assets.push((id, layers));
            }
        }
    }
    if let Some(layers) = map.get_mut("layers").and_then(Json::as_array_mut) {
        plan.root = collect_layers(layers, None);
    }
    plan
}

fn collect_layers(layers: &mut [Json], precomp: Option<&str>) -> Vec<LayerPlan> {
    let mut plans = Vec::with_capacity(layers.len());
    for layer in layers.iter_mut() {
        let mut plan = LayerPlan::default();
        if let Some(obj) = layer.as_object_mut() {
            let label = layer_label(obj, precomp);
            let hidden = obj.get("hd").and_then(Json::as_bool) == Some(true);
            if obj.get("ty").and_then(Json::as_u64) == Some(4)
                && let Some(shapes) = obj.get_mut("shapes").and_then(Json::as_array_mut)
            {
                plan.items = plan_items(shapes, &label, &mut plan.warnings);
            }
            // velato draws nothing of a hidden layer.
            if hidden {
                plan = LayerPlan::default();
            }
        }
        plans.push(plan);
    }
    plans
}

fn item_type(item: &Json) -> &str {
    item.get("ty").and_then(Json::as_str).unwrap_or_default()
}

/// The items as velato turns them into shapes (its `conv_shape`).
fn plan_items(items: &mut [Json], label: &str, warnings: &mut Vec<(K, String)>) -> Vec<Plan> {
    let mut out = Vec::new();
    for item in items.iter_mut() {
        let ty = item_type(item).to_string();
        let Some(obj) = item.as_object_mut() else { continue };
        match ty.as_str() {
            "gr" => {
                let mut split = None;
                let mut sub = Vec::new();
                if let Some(it) = obj.get_mut("it").and_then(Json::as_array_mut) {
                    for child in it.iter_mut() {
                        if item_type(child) == "tr" {
                            // The last transform item is the group's (velato keeps the last).
                            split = child.as_object_mut().and_then(|tr| plan_split(tr, label, warnings));
                        }
                    }
                    sub = plan_items(it, label, warnings);
                }
                if !sub.is_empty() {
                    out.push(Plan::Group(sub, split));
                }
            }
            "fl" | "st" | "gf" | "gs" => out.push(Plan::Draw(plan_draw(obj, &ty, label, warnings))),
            "el" | "rc" | "sh" | "sr" => out.push(Plan::Geometry),
            "rp" => {
                if obj.get("hd").and_then(Json::as_bool) != Some(true) {
                    out.push(Plan::Repeater);
                }
            }
            "tm" => out.push(Plan::Trim),
            _ => {}
        }
    }
    out
}

/// A shape group transform's ANIMATED split position (a static one is already combined by
/// `document_check`): read, and replaced in the document by a placeholder velato reads (the
/// first position, held, written as two keyframes so that velato keeps an animated transform
/// whose position the plan replaces).
fn plan_split(tr: &mut Map<String, Json>, label: &str, warnings: &mut Vec<(K, String)>) -> Option<SplitPlan> {
    let p = tr.get("p")?;
    let split = p.get("s").and_then(Json::as_bool) == Some(true) || (p.get("k").is_none() && p.get("x").is_some());
    if !split {
        return None;
    }
    let (x, y) = (scalar(p.get("x"), 0.0), scalar(p.get("y"), 0.0));
    let (x0, y0) = (first_value(p.get("x")), first_value(p.get("y")));
    tr.insert("p".to_string(), json!({ "a": 1, "k": [{ "t": 0, "s": [x0, y0], "h": 1 }, { "t": 1, "s": [x0, y0], "h": 1 }] }));
    warnings.push((K::SplitPositionApproximated, format!("{label} animates a shape group's position by separate X and Y: the first keyframe's position is used.")));
    Some(SplitPlan { x, y })
}

fn plan_draw(obj: &mut Map<String, Json>, ty: &str, label: &str, warnings: &mut Vec<(K, String)>) -> DrawPlan {
    let mut plan = DrawPlan { is_stroke: ty == "st" || ty == "gs", is_gradient: ty == "gf" || ty == "gs", ..DrawPlan::default() };
    if !plan.is_stroke && obj.get("r").and_then(Json::as_u64) == Some(2) {
        plan.even_odd = true;
        warnings.push((K::EvenOddFillApproximated, format!("{label} fills with the even-odd rule: filled non-zero.")));
    }
    if plan.is_stroke {
        if obj.get("ml").and_then(Json::as_f64).is_some_and(|ml| ml < 0.0) {
            obj.insert("ml".to_string(), json!(0));
        }
        if let Some(items) = obj.get("d").and_then(Json::as_array) {
            let mut lengths = Vec::new();
            let mut offset = Value::Fixed(0.0);
            for d in items {
                match d.get("n").and_then(Json::as_str) {
                    Some("d") | Some("g") => lengths.push(scalar(d.get("v"), 0.0)),
                    Some("o") => offset = scalar(d.get("v"), 0.0),
                    _ => {}
                }
            }
            if !lengths.is_empty() {
                plan.dashes = Some(DashModel { lengths, offset });
                warnings.push((K::StrokeDashesIgnored, format!("{label} has a dashed stroke: drawn solid.")));
            }
        }
    }
    if plan.is_gradient {
        if let Some(o) = obj.get("o") {
            if !is_static_100(o) {
                warnings.push((K::GradientOpacityIgnored, format!("{label} has a gradient with its own opacity: drawn at full opacity.")));
            }
            plan.opacity = Some(scalar(Some(o), 100.0));
        }
        plan.gradient = gradient_model(obj.get("g"));
    }
    plan
}

fn is_static_100(v: &Json) -> bool {
    match v.get("k") {
        Some(Json::Number(n)) => n.as_f64() == Some(100.0),
        Some(Json::Array(a)) if a.len() == 1 => a[0].as_f64() == Some(100.0),
        _ => false,
    }
}

/// A gradient's colours as per-number values, when they hold opacity stops (without them
/// velato draws the colour stops exactly and nothing is changed).
fn gradient_model(g: Option<&Json>) -> Option<GradientModel> {
    let g = g?;
    let count = g.get("p").and_then(Json::as_u64)? as usize;
    let k = g.get("k")?.get("k")?;
    let items = k.as_array()?;
    let elements: Vec<Value<f64>> = if items.first().is_some_and(|f| f.get("t").is_some()) {
        let frames: Vec<&Json> = items.iter().filter(|f| f.get("t").is_some()).collect();
        let values: Vec<Vec<f64>> = frames.iter().map(|f| f.get("s").and_then(Json::as_array).map(|s| s.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default()).collect();
        let n = values.iter().map(Vec::len).min().unwrap_or(0);
        let times = keyframe_times(&frames);
        (0..n).map(|j| Value::Animated(Animated { times: times.clone(), values: values.iter().map(|v| v[j]).collect() })).collect()
    } else {
        items.iter().map(|v| Value::Fixed(v.as_f64().unwrap_or(0.0))).collect()
    };
    (elements.len() > count * 4 + 1).then_some(GradientModel { count, elements })
}

/// A scalar property (`{"a", "k"}`) as velato's value (its `conv_scalar`): a fixed number, or
/// keyframes of `t`, `s`, the easing handles `i` / `o` and hold `h`.
pub(crate) fn scalar(prop: Option<&Json>, default: f64) -> Value<f64> {
    let Some(k) = prop.and_then(|p| p.get("k")) else { return Value::Fixed(default) };
    match k {
        Json::Number(n) => Value::Fixed(n.as_f64().unwrap_or(default)),
        Json::Array(items) if items.first().is_some_and(|f| f.get("t").is_some()) => {
            let frames: Vec<&Json> = items.iter().filter(|f| f.get("t").is_some()).collect();
            let values = frames.iter().map(|f| number_or_first(f.get("s")).unwrap_or(default)).collect();
            Value::Animated(Animated { times: keyframe_times(&frames), values })
        }
        Json::Array(items) => Value::Fixed(items.first().and_then(Json::as_f64).unwrap_or(default)),
        _ => Value::Fixed(default),
    }
}

/// The first value of a scalar property (its first keyframe's).
fn first_value(prop: Option<&Json>) -> f64 {
    match prop.and_then(|p| p.get("k")) {
        Some(Json::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Json::Array(items)) => match items.first() {
            Some(Json::Number(n)) => n.as_f64().unwrap_or(0.0),
            Some(kf) => number_or_first(kf.get("s")).unwrap_or(0.0),
            None => 0.0,
        },
        _ => 0.0,
    }
}

fn number_or_first(v: Option<&Json>) -> Option<f64> {
    match v? {
        Json::Number(n) => n.as_f64(),
        Json::Array(a) => a.first().and_then(Json::as_f64),
        _ => None,
    }
}

fn keyframe_times(frames: &[&Json]) -> Vec<Time> {
    let handle = |h: Option<&Json>| -> Option<EasingHandle> {
        let h = h?;
        Some(EasingHandle { x: number_or_first(h.get("x")).unwrap_or(0.0), y: number_or_first(h.get("y")).unwrap_or(0.0) })
    };
    frames
        .iter()
        .map(|f| Time {
            frame: f.get("t").and_then(Json::as_f64).unwrap_or(0.0),
            in_tangent: handle(f.get("i")),
            out_tangent: handle(f.get("o")),
            hold: matches!(f.get("h"), Some(Json::Bool(true))) || f.get("h").and_then(Json::as_u64) == Some(1),
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Changing velato's model

/// Applies the plan to velato's model; returns the table of special draws. Features of a layer
/// whose shapes do not match the walk are reported instead.
pub(crate) fn apply(plan: FeaturePlan, composition: &mut velato::Composition, warnings: &mut WarningList) -> Vec<SpecialDraw> {
    let mut specials = Vec::new();
    apply_layers(plan.root, &mut composition.layers, &mut specials, warnings);
    for (id, layers) in plan.assets {
        match composition.assets.get_mut(&id) {
            Some(model) => apply_layers(layers, model, &mut specials, warnings),
            None => layers.into_iter().for_each(|l| report(l, warnings)),
        }
    }
    specials
}

fn report(plan: LayerPlan, warnings: &mut WarningList) {
    for (kind, message) in plan.warnings {
        warnings.add(kind, message);
    }
}

fn apply_layers(plans: Vec<LayerPlan>, layers: &mut [Layer], specials: &mut Vec<SpecialDraw>, warnings: &mut WarningList) {
    if plans.len() != layers.len() {
        plans.into_iter().for_each(|l| report(l, warnings));
        return;
    }
    for (plan, layer) in plans.into_iter().zip(layers.iter_mut()) {
        if plan.items.is_empty() {
            continue;
        }
        match &mut layer.content {
            Content::Shape(shapes) if matches(&plan.items, shapes) => patch(plan.items, shapes, specials),
            _ => report(plan, warnings),
        }
    }
}

fn is_gradient(brush: &Brush) -> bool {
    matches!(brush, Brush::Fixed(peniko::Brush::Gradient(_)) | Brush::Animated(animated::Brush::Gradient(_)))
}

/// True when velato's shapes are the plan's, kind for kind.
fn matches(plans: &[Plan], shapes: &[Shape]) -> bool {
    plans.len() == shapes.len()
        && plans.iter().zip(shapes).all(|(plan, shape)| match (plan, shape) {
            (Plan::Group(p, split), Shape::Group(s, transform)) => matches(p, s) && (split.is_none() || matches!(transform, Some(GroupTransform { transform: Transform::Animated(_), .. }))),
            (Plan::Geometry, Shape::Geometry(_)) | (Plan::Repeater, Shape::Repeater(_)) | (Plan::Trim, Shape::Trim(_)) => true,
            (Plan::Draw(d), Shape::Draw(m)) => d.is_stroke == m.stroke.is_some() && d.is_gradient == is_gradient(&m.brush),
            _ => false,
        })
}

fn neutral_stops() -> peniko::ColorStops {
    let mut stops = peniko::ColorStops::new();
    stops.push((0.0f32, peniko::color::palette::css::WHITE).into());
    stops.push((1.0f32, peniko::color::palette::css::WHITE).into());
    stops
}

fn patch(plans: Vec<Plan>, shapes: &mut [Shape], specials: &mut Vec<SpecialDraw>) {
    for (plan, shape) in plans.into_iter().zip(shapes.iter_mut()) {
        match (plan, shape) {
            (Plan::Group(p, split), Shape::Group(s, transform)) => {
                patch(p, s, specials);
                if let (Some(split), Some(GroupTransform { transform: Transform::Animated(t), .. })) = (split, transform) {
                    t.position = animated::Position::SplitValues((split.x, split.y));
                }
            }
            (Plan::Draw(mut d), Shape::Draw(m)) => {
                if let Some(opacity) = d.opacity.take() {
                    m.opacity = opacity;
                }
                if d.is_special() {
                    if d.gradient.is_some() {
                        match &mut m.brush {
                            Brush::Fixed(peniko::Brush::Gradient(g)) => g.stops = neutral_stops(),
                            Brush::Animated(animated::Brush::Gradient(g)) => g.stops = velato::model::ColorStops::Fixed(neutral_stops()),
                            _ => {}
                        }
                    }
                    let index = specials.len();
                    specials.push(SpecialDraw { rule: if d.even_odd { LottieFillRule::EvenOdd } else { LottieFillRule::NonZero }, stroke: m.stroke.take(), dashes: d.dashes, gradient: d.gradient });
                    m.stroke = Some(marker_stroke(index));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_width_carries_the_frame_to_a_millionth() {
        //Arrange
        let marker = marker_stroke(7);
        for frame in [-1234.5, -1.0, 0.0, 0.25, 10.0, 59.999, 1.0e5 + 0.5] {
            //Act
            let stroke = marker.evaluate(frame).into_owned();
            //Assert
            assert_eq!(marked(&stroke).map(|m| m.0), Some(7));
            assert!((stroke.width - frame).abs() < 1e-6, "{frame} came back as {}", stroke.width);
        }
        assert_eq!(marked(&kurbo::Stroke::new(3.0).with_miter_limit(0.0)), None, "a real stroke is not a marker");
    }

    #[test]
    fn colour_and_opacity_stops_merge_at_every_offset_of_either() {
        //Arrange: red at 0, blue at 1; opaque at 0 and 1, clear at 0.5
        let raw = [0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.5, 0.0, 1.0, 1.0];
        //Act
        let stops = merge_stops(&raw, 2);
        //Assert
        assert_eq!(stops, vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (0.5, [0.5, 0.0, 0.5, 0.0]), (1.0, [0.0, 0.0, 1.0, 1.0])]);
    }

    #[test]
    fn a_hard_colour_edge_is_kept_as_two_stops() {
        //Arrange: red to 0.5, then green from 0.5; opacity 1 to 0 across
        let raw = [0.0, 1.0, 0.0, 0.0, 0.5, 1.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0];
        //Act
        let stops = merge_stops(&raw, 4);
        //Assert
        assert_eq!(stops.len(), 4);
        assert_eq!(stops[1], (0.5, [1.0, 0.0, 0.0, 0.5]));
        assert_eq!(stops[2], (0.5, [0.0, 1.0, 0.0, 0.5]));
    }

    #[test]
    fn dash_patterns_follow_the_players_rules() {
        //Arrange
        let model = |v: &[f64]| DashModel { lengths: v.iter().map(|x| Value::Fixed(*x)).collect(), offset: Value::Fixed(3.0) };
        //Act + Assert
        assert_eq!(model(&[4.0, 2.0]).evaluate(0.0), Some((vec![4.0, 2.0], 3.0)));
        assert_eq!(model(&[5.0]).evaluate(0.0), Some((vec![5.0, 5.0], 3.0)), "an odd count is repeated");
        assert_eq!(model(&[0.0, 0.0]).evaluate(0.0), None, "nothing to dash: solid");
        assert_eq!(model(&[4.0, -1.0]).evaluate(0.0), None, "a negative length: solid");
    }
}
