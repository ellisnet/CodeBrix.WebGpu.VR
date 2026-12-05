//! Crate-internal: a [`DrawingDescription`] (plain data) turned into the crate's
//! [`DrawingSession`] (its retained model, which records itself into a frame's vector scene).
//! Done on the render thread (the session is single-threaded: it shares parts through `Rc`).
//!
//! What is made per frame rather than once: particle systems (a particle element is the system
//! evaluated at a time, so it is made again at each new time) and a layer transition whose
//! progress follows a track. Everything else the session evaluates itself at its time
//! (bindings, time windows, sprites, captions, SVG and Lottie playback, ripples, boil).

use std::collections::HashMap;
use std::rc::Rc;

use crate::animation::{AnimationTimeline, CubicBezierEasing, Easing, EasingKind, FloatTrack, Keyframe, KeyframeTrack, TimelineCue, TrackValue};
use crate::color::Color;
use crate::drawing_session::{DrawingSession, SessionRenderOptions};
use crate::drawing_session_options::DrawingSessionOptions;
use crate::effects::DrawingMask;
use crate::formations::{FormationMember, FormationPose, IArrivalPath};
use crate::geometry::PointF;
use crate::models::{BindingTarget, BoundTrack, ElementId};
use crate::rendering::DebugOverlay;
use crate::shapes::{ArrowShape, BrushStrokeShape, BrushStrokesShape, CircleShape, DrawingGroup, DrawingShape, EllipseShape, ImageShape, LineShape, NoiseShape, ParticlesShape, PathShape, PolylineShape, RectangleShape, SpriteShape, TextBlockShape, TextShape};
use crate::shapes::ShapeKind;
use crate::strokes::{BrushStrokeMorph, BrushStrokeSet, BrushTips, StrokeAnchor, StrokeColor, StrokeColorSource, StrokePair, StrokePickup};
use crate::svg::DrawingSvgShape;
use crate::lottie::DrawingLottieShape;
use crate::text::{FontRegistry, TextLayoutEngine};
use crate::vr::description::*;

/// A particle element made again at each new time: the element (or the group a falloff element is drawn as) and
/// what makes it. Only the element's KIND is replaced each time, so its id, transform, opacity and bound values stay.
pub(crate) struct ParticleSlot {
    pub(crate) id: ElementId,
    pub(crate) system: crate::planes::DrawingParticleSystem,
    pub(crate) softness: Option<f32>,
}

/// A description made into a session.
pub(crate) struct Built {
    pub(crate) session: DrawingSession,
    /// Managed-side element ids -> the session's.
    pub(crate) ids: HashMap<u32, ElementId>,
    pub(crate) particles: Vec<ParticleSlot>,
    /// The layer transition when its progress follows a track: (outgoing, incoming, transition,
    /// progress track).
    pub(crate) transition_track: Option<(String, String, crate::planes::DrawingTransition, FloatTrack)>,
    pub(crate) timeline: Option<AnimationTimeline>,
    pub(crate) render_options: SessionRenderOptions,
}

/// The easing function of a segment, for keys and cues.
fn curve(easing: EasingDescription, curves: &[SampledCurve]) -> Result<Option<Box<dyn Fn(f64) -> f64>>, String> {
    Ok(match easing {
        EasingDescription::Kind(_) | EasingDescription::Hold => None,
        EasingDescription::CubicBezier(x1, y1, x2, y2) => {
            let bezier = CubicBezierEasing::new(x1, y1, x2, y2).ok_or_else(|| format!("A cubic Bezier easing needs x1 and x2 within 0..1 (they were {x1} and {x2})."))?;
            Some(Box::new(move |t| bezier.evaluate(t)))
        }
        EasingDescription::Steps(count, position) => {
            Easing::steps(0.5, count, position).ok_or_else(|| format!("Steps easing needs a step count of 1 or more (it was {count})."))?;
            Some(Box::new(move |t| Easing::steps(t, count, position).unwrap_or(t)))
        }
        EasingDescription::Sampled(i) => {
            let c = curves.get(i).ok_or_else(|| format!("A key names sampled curve {i}, but the description has {} curves.", curves.len()))?.clone();
            if c.samples.len() < 2 {
                return Err(format!("Sampled curve {i} has {} samples; a curve needs at least 2.", c.samples.len()));
            }
            Some(Box::new(move |t| c.evaluate(t)))
        }
    })
}

fn track_of<T: TrackValue>(d: &TrackDescription, curves: &[SampledCurve], value: impl Fn(&[f32; 4]) -> T) -> Result<KeyframeTrack<T>, String> {
    let mut track = KeyframeTrack::<T>::new();
    for k in &d.keys {
        let v = value(&k.value);
        match (k.easing, curve(k.easing, curves)?) {
            (EasingDescription::Hold, _) => track.add_key(Keyframe::hold(k.time, v)?),
            (EasingDescription::Kind(kind), _) => track.add_key(Keyframe::new(k.time, v, kind)?),
            (_, Some(f)) => track.add_key(Keyframe::with_curve(k.time, v, f)?),
            (_, None) => unreachable!("every other easing has a curve"),
        };
    }
    Ok(track.with_loop_mode(d.loop_mode))
}

fn color_of(v: &[f32; 4]) -> Color {
    let b = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    Color::from_rgba(b(v[0]), b(v[1]), b(v[2]), b(v[3]))
}

/// A track description as the session's bound track.
pub(crate) fn bound_track(d: &TrackDescription, curves: &[SampledCurve]) -> Result<BoundTrack, String> {
    Ok(match d.kind {
        TrackKind::Float => BoundTrack::Float(track_of::<f32>(d, curves, |v| v[0])?),
        TrackKind::Point => BoundTrack::Point(track_of::<PointF>(d, curves, |v| PointF::new(v[0], v[1]))?),
        TrackKind::Color => BoundTrack::Color(track_of::<Color>(d, curves, color_of)?),
        TrackKind::Bool => BoundTrack::Bool(track_of::<bool>(d, curves, |v| v[0] >= 0.5)?),
    })
}

fn float_track(tracks: &[TrackDescription], curves: &[SampledCurve], i: usize, what: &str) -> Result<FloatTrack, String> {
    let d = tracks.get(i).ok_or_else(|| format!("{what} names track {i}, but the description has {} tracks.", tracks.len()))?;
    match bound_track(d, curves)? {
        BoundTrack::Float(t) => Ok(t),
        _ => Err(format!("{what} needs a float track; track {i} is a {:?} track.", d.kind)),
    }
}

/// Train options with their tracks made.
fn train_options(o: &TrainOptionsDescription, tracks: &[TrackDescription], curves: &[SampledCurve]) -> Result<crate::models::PathTrainOptions, String> {
    let opt = |i: Option<usize>, what: &str| i.map(|i| float_track(tracks, curves, i, what)).transpose();
    Ok(crate::models::PathTrainOptions {
        spacing: o.spacing,
        spacing_scale: opt(o.spacing_scale, "A train's spacing scale")?,
        stagger: o.stagger,
        order: o.order,
        orient_to_path: o.orient_to_path,
        rotation_offset: o.rotation_offset,
        extend_beyond_ends: o.extend_beyond_ends,
        roll_radius: o.roll_radius,
        roll_on_baseline: o.roll_on_baseline,
        upright_at_progress: o.upright_at_progress,
        scale_along_path: opt(o.scale_along_path, "A train's scale along the path")?,
        opacity_along_path: opt(o.opacity_along_path, "A train's opacity along the path")?,
        anchor_at_center: o.anchor_at_center,
        settle_in_place: o.settle_in_place,
    })
}

/// An application's way in, sampled (C# code implementing `IArrivalPath`): poses at evenly spaced times between the
/// start and the arrival, linearly interpolated.
struct SampledArrival {
    poses: Vec<FormationPose>,
    start: f64,
    arrival: f64,
}

impl IArrivalPath for SampledArrival {
    fn target(&self) -> FormationPose {
        self.get_pose_at(self.arrival)
    }

    fn start_time(&self) -> f64 {
        self.start
    }

    fn arrival_time(&self) -> f64 {
        self.arrival
    }

    fn get_pose_at(&self, seconds: f64) -> FormationPose {
        let n = self.poses.len();
        let span = (self.arrival - self.start).max(1e-9);
        let x = ((seconds - self.start) / span).clamp(0.0, 1.0) * (n - 1) as f64;
        let i = (x.floor() as usize).min(n.saturating_sub(2));
        let f = (x - i as f64) as f32;
        let (a, b) = (self.poses[i], self.poses[(i + 1).min(n - 1)]);
        let mix = |p: f32, q: f32| p + (q - p) * f;
        FormationPose::new(mix(a.x, b.x), mix(a.y, b.y), mix(a.rotation, b.rotation), mix(a.scale_x, b.scale_x), mix(a.scale_y, b.scale_y))
    }
}

/// A way in as the crate's path.
fn arrival_path(p: &ArrivalPathDescription) -> Result<Rc<dyn IArrivalPath>, String> {
    use crate::formations::{CurvedArrival, SpiralArrival, StraightArrival, SwayingFallArrival};
    Ok(match p {
        ArrivalPathDescription::Straight { start, target, start_time, arrival_time, easing } => Rc::new(StraightArrival::new(*start, *target, *start_time, *arrival_time, Some(*easing))?),
        ArrivalPathDescription::Curved { start, target, start_time, arrival_time, options } => Rc::new(CurvedArrival::new(*start, *target, *start_time, *arrival_time, *options)?),
        ArrivalPathDescription::Spiral { target, start_time, arrival_time, start_radius, options } => Rc::new(SpiralArrival::new(*target, *start_time, *arrival_time, *start_radius, *options)?),
        ArrivalPathDescription::SwayingFall { target, start_time, arrival_time, parameters, air_offset } => {
            let air: Option<Rc<dyn Fn(f64) -> f64>> = match air_offset {
                Some(samples) if samples.len() >= 2 => {
                    let (s, a, samples) = (*start_time, *arrival_time, samples.clone());
                    Some(Rc::new(move |t: f64| {
                        let n = samples.len();
                        let x = ((t - s) / (a - s).max(1e-9)).clamp(0.0, 1.0) * (n - 1) as f64;
                        let i = (x.floor() as usize).min(n - 2);
                        samples[i] + (samples[i + 1] - samples[i]) * (x - i as f64)
                    }))
                }
                Some(_) => return Err("A swaying fall's sampled air offset needs at least 2 samples.".to_string()),
                None => None,
            };
            Rc::new(SwayingFallArrival::from_parameters(*target, *start_time, *arrival_time, *parameters, air)?)
        }
        ArrivalPathDescription::Sampled { start_time, arrival_time, poses } => {
            if poses.len() < 2 || !(arrival_time > start_time) {
                return Err("A sampled way in needs at least 2 poses and an arrival after its start.".to_string());
            }
            Rc::new(SampledArrival { poses: poses.clone(), start: *start_time, arrival: *arrival_time })
        }
    })
}

struct Maker<'a> {
    resources: &'a DrawingResources,
    fonts: &'a FontRegistry,
    /// The time a particle element is first made at.
    time: f64,
    /// Stroke sets whose anchors follow elements: (the set's managed-side id, its anchors),
    /// resolved once every element has its session id.
    follow_anchors: std::cell::RefCell<Vec<(u32, Vec<AnchorDescription>)>>,
    /// Every particle element (anywhere: on a layer or inside a group), made again at each new time.
    particle_slots: std::cell::RefCell<Vec<ParticleSlot>>,
}

impl Maker<'_> {
    fn resource<'r, T>(list: &'r [T], i: usize, what: &str) -> Result<&'r T, String> {
        list.get(i).ok_or_else(|| format!("An element names {what} {i}, but the resources hold {}.", list.len()))
    }

    /// A stroke set of the resources, with its own weights.
    fn stroke_set(&self, i: usize) -> Result<BrushStrokeSet, String> {
        let r = Self::resource(&self.resources.stroke_sets, i, "stroke set")?;
        let set = BrushStrokeSet::new(r.records.to_vec())?;
        match &r.own_weights {
            Some(w) => set.with_own_weights(w.to_vec()),
            None => Ok(set),
        }
    }

    /// The element's own shape, without the common properties (`owner` is the element's
    /// managed-side id).
    fn kind(&self, owner: u32, kind: &ElementKind, group_mask: Option<&MaskDescription>, ids: &mut HashMap<u32, ElementId>) -> Result<DrawingShape, String> {
        Ok(match kind {
            ElementKind::Line { x1, y1, x2, y2, options } => LineShape::new(*x1, *y1, *x2, *y2, options.clone())?.into(),
            ElementKind::Arrow { x1, y1, x2, y2, options } => ArrowShape::new(*x1, *y1, *x2, *y2, options.clone())?.into(),
            ElementKind::Circle { center, radius, options, fill } => match fill {
                Some(f) => CircleShape::with_fill(center.x, center.y, *radius, f.clone())?.into(),
                None => CircleShape::new(center.x, center.y, *radius, options.clone())?.into(),
            },
            ElementKind::Ellipse { center, radius_x, radius_y, options, fill } => match fill {
                Some(f) => EllipseShape::with_fill(center.x, center.y, *radius_x, *radius_y, f.clone())?.into(),
                None => EllipseShape::new(center.x, center.y, *radius_x, *radius_y, options.clone())?.into(),
            },
            ElementKind::Rectangle { rect, options, fill } => match fill {
                Some(f) => RectangleShape::with_fill(rect.x, rect.y, rect.width, rect.height, f.clone(), options.corner_radius)?.into(),
                None => RectangleShape::new(rect.x, rect.y, rect.width, rect.height, options.clone())?.into(),
            },
            ElementKind::Polyline { points, options, fill } => match fill {
                Some(f) => PolylineShape::with_fill(points, f.clone())?.into(),
                None => PolylineShape::new(points, options.clone())?.into(),
            },
            ElementKind::Path { geometry, stroke, stroke_color, fill_color, fill, trim, morph } => {
                let mut path = match stroke {
                    Some(s) => PathShape::with_style(geometry.clone(), s.clone(), *stroke_color, *fill_color, fill.clone()),
                    None => match (fill, fill_color) {
                        (Some(f), _) => PathShape::with_fill(geometry.clone(), f.clone()),
                        (None, Some(c)) => PathShape::with_fill_color(geometry.clone(), *c),
                        (None, None) => return Err("A path element needs a stroke, a fill or a fill colour.".to_string()),
                    },
                };
                if let Some(m) = morph {
                    path.attach_morph(crate::paths::PathMorph::new(geometry.clone(), m.to.clone(), m.samples)?, m.fraction)?;
                }
                path.set_trim_start(trim.0)?;
                path.set_trim_end(trim.1)?;
                path.set_trim_offset(trim.2)?;
                path.into()
            }
            ElementKind::Text { text, origin, size, options, fill, shaping } => match fill {
                Some(f) => TextShape::with_fill_and_shaping(text, origin.x, origin.y, *size, self.fonts, f.clone(), options.clone(), *shaping)?.into(),
                None => TextShape::new_with_shaping(text, origin.x, origin.y, *size, self.fonts, options.clone(), *shaping)?.into(),
            },
            ElementKind::TextBlock { runs, layout, origin, color, look, shaping } => {
                let laid = TextLayoutEngine::layout_runs_with_shaping(self.fonts, runs, Some(layout), *shaping)?;
                match look {
                    None => TextBlockShape::new(laid, origin.x, origin.y, *color)?.into(),
                    Some(l) => {
                        let mut block = match (&l.stroke, &l.fill) {
                            (None, None) => TextBlockShape::new(laid, origin.x, origin.y, *color)?,
                            (None, Some(f)) if l.fill_color.is_none() => TextBlockShape::with_fill(laid, origin.x, origin.y, f.clone())?,
                            (stroke, fill) => TextBlockShape::with_stroke(laid, origin.x, origin.y, stroke.clone(), crate::shapes::TextBlockStrokeOptions { stroke_color: *color, fill_color: l.fill_color, fill: fill.clone() })?,
                        };
                        block.set_reveal_unit(l.reveal_unit);
                        if l.reveal_count.is_finite() {
                            block.set_reveal_count(l.reveal_count)?;
                        }
                        block.set_reveal_softness(l.reveal_softness)?;
                        block.set_stroke_placement(l.stroke_placement);
                        block.set_merge_overlaps(l.merge_overlaps);
                        if l.clusters != (0, -1) {
                            block = block.with_cluster_range(l.clusters.0, l.clusters.1);
                        }
                        block.into()
                    }
                }
            }
            ElementKind::Image { image, destination, options } => ImageShape::new(Self::resource(&self.resources.images, *image, "picture")?.clone(), *destination, options.clone())?.into(),
            ElementKind::Sprite { sheet, destination, options } => SpriteShape::new(Self::resource(&self.resources.sprite_sheets, *sheet, "sprite sheet")?.clone(), *destination, options.clone())?.into(),
            ElementKind::Noise { rect, kind, seed, frequency, options } => NoiseShape::new(rect.x, rect.y, rect.width, rect.height, *kind, *seed, *frequency, options.clone())?.into(),
            ElementKind::Particles { system, softness, .. } => ParticlesShape::new(system, self.time, *softness)?.into(),
            ElementKind::Group { color, children } => {
                let mut group = DrawingGroup::new(*color);
                if let Some(m) = group_mask {
                    group.set_mask(Some(mask(m)?));
                }
                for child in children {
                    let shape = self.element(child, ids)?;
                    let id = group.add(shape);
                    if child.id != 0 {
                        ids.insert(child.id, id);
                    }
                }
                group.into()
            }
            ElementKind::BrushStroke { center, length, width, angle, options, fill, progress } => {
                let stroke = match fill {
                    Some(f) => BrushStrokeShape::with_fill(center.x, center.y, *length, *width, *angle, options.bend, options.profile, f.clone())?,
                    None => BrushStrokeShape::new(center.x, center.y, *length, *width, *angle, options.clone())?,
                };
                stroke.with_progress(*progress).into()
            }
            ElementKind::BrushStrokes { set, options, tips, anchors, pickup, transition } => {
                let mut shape = match transition {
                    None => BrushStrokesShape::new(self.stroke_set(*set)?, options.clone())?,
                    Some(t) => {
                        let pairs = t.pairs.iter().map(|(from, to)| StrokePair { from: *from, to: *to }).collect();
                        let morph = BrushStrokeMorph::from_pairs(&self.stroke_set(t.from)?, &self.stroke_set(t.to)?, pairs, t.seed)?;
                        BrushStrokesShape::morph_with_delays(morph, options.clone(), t.spread, t.delays.clone())?.with_morph_fraction(t.fraction)
                    }
                };
                if let Some(i) = tips {
                    let r = Self::resource(&self.resources.tips, *i, "set of brush tips")?;
                    shape = shape.with_tips(BrushTips::from_levels(r.size, r.count, r.levels.to_vec())?);
                }
                // Anchors that follow an element are resolved once every element has its id.
                let fixed = anchors.iter().map(|a| match a {
                    AnchorDescription::Fixed(t) => StrokeAnchor::Fixed(*t),
                    AnchorDescription::FollowElement(_) => StrokeAnchor::Fixed(crate::models::DrawingTransform::default()),
                });
                shape = shape.with_anchors(fixed.collect())?;
                if anchors.iter().any(|a| matches!(a, AnchorDescription::FollowElement(_))) {
                    self.follow_anchors.borrow_mut().push((owner, anchors.clone()));
                }
                if let Some(p) = pickup {
                    let picture = Self::resource(&self.resources.images, p.source, "picture")?.clone();
                    let pickup = StrokePickup { source: StrokeColorSource::Picture(picture), place: p.place, taps: p.taps, own_weight: p.own_weight, rules: p.rules.clone() };
                    shape = shape.with_color(StrokeColor::Picked(pickup))?;
                }
                shape.into()
            }
            ElementKind::Svg { document, destination, aspect, view } => {
                let mut shape = DrawingSvgShape::new(Self::resource(&self.resources.svgs, *document, "SVG document")?.clone(), *destination, *aspect);
                shape.source = view.source;
                shape.clip_to_document = view.clip_to_document;
                shape.play_document_animations = view.play;
                shape.clock = view.clock;
                shape.document_time_offset = view.time_offset;
                shape.document_time_scale = view.time_scale;
                shape.loop_document_animations = view.looped;
                shape.document_time_hold = view.hold;
                for p in &view.parts {
                    let part = shape.get_part_mut(&p.id)?;
                    part.translation = p.translation;
                    part.rotation = p.rotation;
                    part.scale_x = p.scale_x;
                    part.scale_y = p.scale_y;
                    part.pivot = p.pivot;
                    part.opacity = p.opacity;
                    part.is_visible = p.visible;
                    part.trim_start = p.trim_start;
                    part.trim_end = p.trim_end;
                }
                for request in shape.image_requests() {
                    let found = view.images.iter().find(|(href, _)| svg_image_matches(&request, href));
                    if let Some((_, i)) = found {
                        let picture = Self::resource(&self.resources.images, *i, "picture")?.clone();
                        shape.set_image(&request, picture);
                    }
                }
                shape.into()
            }
            ElementKind::Lottie { document, destination, aspect, options, images } => {
                let mut shape = DrawingLottieShape::new(Self::resource(&self.resources.lotties, *document, "Lottie document")?.clone(), *destination, *aspect, options.clone())?;
                for (asset, i) in images {
                    shape.set_image(asset, Self::resource(&self.resources.images, *i, "picture")?.clone());
                }
                shape.into()
            }
            ElementKind::Ownership { size, owners, elements, colors, destination, options } => crate::shapes::OwnershipShape::from_owners(*size, owners, *elements, colors, *destination, options.clone())?.into(),
            ElementKind::Captions { .. } => return Err("Captions are drawn on a layer of their own, not inside a group.".to_string()),
        })
    }

    /// The element's shape with its common properties.
    fn element(&self, e: &ElementDescription, ids: &mut HashMap<u32, ElementId>) -> Result<DrawingShape, String> {
        if e.mask.is_some() && !matches!(e.kind, ElementKind::Group { .. }) {
            return Err(format!("Element {} has a mask, but only groups and layers carry masks.", e.id));
        }
        let mut shape = self.kind(e.id, &e.kind, e.mask.as_ref(), ids)?;
        if let ElementKind::Particles { system, softness, falloff } = &e.kind {
            // A falloff element whose opacity or blend applies to the dots as a whole: a group composites them first.
            if *falloff && (e.opacity < 1.0 || e.blend != crate::drawing_session_blend::SessionBlendMode::Normal) {
                let mut group = DrawingGroup::new(None);
                group.add(shape);
                shape = group.into();
            }
            self.particle_slots.borrow_mut().push(ParticleSlot { id: shape.id(), system: system.clone(), softness: *softness });
        }
        Ok(apply_common(shape, e))
    }
}

fn apply_common(shape: DrawingShape, e: &ElementDescription) -> DrawingShape {
    let mut shape = shape.with_transform(e.transform).with_opacity(e.opacity).with_blend_mode(e.blend).with_time_window(e.time_window.0, e.time_window.1).with_is_safe_area_checked(e.safe_area_checked);
    shape.set_effects(e.effects);
    shape
}

fn mask(m: &MaskDescription) -> Result<DrawingMask, String> {
    Ok(match m {
        MaskDescription::Inside(g) => DrawingMask::inside(g.clone()),
        MaskDescription::Outside(g) => DrawingMask::outside(g.clone()),
        MaskDescription::FromLayer(name) => DrawingMask::from_layer(name, false),
        MaskDescription::FromLayerInverted(name) => DrawingMask::from_layer(name, true),
        MaskDescription::Plane { width, height, values, destination, invert } => {
            let plane = crate::planes::DrawingPlane::from_data(*width, *height, values.to_vec())?;
            DrawingMask::from_plane(&plane, *destination, *invert)?
        }
    })
}

/// Whether an SVG image request is the one a picture was supplied for: an external reference by its text, an
/// embedded `data:` URL by its decoded bytes.
fn svg_image_matches(request: &crate::svg::SvgImageSource, href: &str) -> bool {
    match request {
        crate::svg::SvgImageSource::Href(h) => h == href,
        crate::svg::SvgImageSource::Encoded { bytes, .. } => {
            let Some(payload) = href.strip_prefix("data:").and_then(|rest| rest.split_once(";base64,")).map(|(_, data)| data) else { return false };
            base64_decode(payload).is_some_and(|decoded| decoded == **bytes)
        }
    }
}

/// Standard base64 (whitespace skipped, padding optional); None when it is not base64.
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Makes the session a description describes, its elements' particle slots made at `time`.
pub(crate) fn build(d: &DrawingDescription, resources: &DrawingResources, fonts: &FontRegistry, time: f64) -> Result<Built, String> {
    let mut session = DrawingSession::new(DrawingSessionOptions { calibration_size: d.calibration_size, layer_opacity: d.layer_opacity, background_fill_color: d.background, surface_clear_color: d.surface_clear, fonts: Some(fonts.clone()), ..DrawingSessionOptions::default() });
    session.set_opacity(d.opacity);
    if let Some(i) = d.background_image {
        let image = resources.images.get(i).ok_or_else(|| format!("The background picture names picture {i}, which the resources do not have."))?;
        session.set_background_image(Some(image.clone()));
    }
    let maker = Maker { resources, fonts, time, follow_anchors: std::cell::RefCell::new(Vec::new()), particle_slots: std::cell::RefCell::new(Vec::new()) };
    let mut ids = HashMap::new();
    let mut particles = Vec::new();
    for l in &d.layers {
        if session.get_layer(&l.name).is_some() {
            return Err(format!("Two layers are named '{}': layer names must be unique.", l.name));
        }
        let layer = session.add_layer(&l.name, l.color);
        layer.set_opacity(l.opacity);
        layer.set_is_visible(l.visible);
        layer.set_parallax(l.parallax)?;
        layer.set_time_window(l.time_window.0, l.time_window.1);
        layer.set_transform(l.transform);
        layer.set_blend_mode(l.blend);
        layer.set_effects(l.effects);
        layer.set_frame_operations(l.frame_operations);
        layer.set_surface_finish(l.surface_finish)?;
        layer.set_mask(l.mask.as_ref().map(mask).transpose()?);
        layer.set_refraction(l.refraction.clone())?;
        layer.set_reflection(l.reflection.clone())?;
        layer.set_is_safe_area_checked(l.safe_area_checked);
        for e in &l.elements {
            let id = if let ElementKind::Captions { track, layout, style, placement } = &e.kind {
                let layout = match layout {
                    Some(l) => *l,
                    None => crate::layout::DrawingLayout::new(d.calibration_size)?,
                };
                let presenter = crate::captions::CaptionPresenter::new(track.clone(), fonts, layout, style.clone())?.with_placement(*placement);
                session.set_active_layer(&l.name);
                let id = session.draw_captions_with(presenter);
                if let Some(shape) = session.find_element_mut(id) {
                    shape.set_opacity(e.opacity);
                    shape.set_time_window(e.time_window.0, e.time_window.1);
                }
                id
            } else {
                let shape = maker.element(e, &mut ids)?;
                let layer = session.get_layer_mut(&l.name).expect("the layer was just added");
                layer.add_element(shape)
            };
            if e.id != 0 && ids.insert(e.id, id).is_some() {
                return Err(format!("Two elements have the id {}: element ids must be unique.", e.id));
            }
        }
    }
    // Stroke anchors that follow elements, now that every element has its session id.
    for (owner, anchors) in maker.follow_anchors.take() {
        let mut list = Vec::with_capacity(anchors.len());
        for a in anchors {
            list.push(match a {
                AnchorDescription::Fixed(t) => StrokeAnchor::Fixed(t),
                AnchorDescription::FollowElement(id) => StrokeAnchor::FollowElement(*ids.get(&id).ok_or_else(|| format!("A stroke anchor follows element {id}, which the description does not have."))?),
            });
        }
        let set = ids.get(&owner).and_then(|sid| session.find_element_mut(*sid));
        match set.map(|s| s.kind_mut()) {
            Some(ShapeKind::BrushStrokes(b)) => b.set_anchors(list)?,
            _ => return Err(format!("A stroke set with anchors that follow elements needs an id of its own (element {owner}).")),
        }
    }
    particles.extend(maker.particle_slots.take());
    session.set_camera(d.camera.clone());
    // Formations: the members' travelling elements (made and placed by the managed side) posed by the time.
    for f in &d.formations {
        let mut members = Vec::with_capacity(f.members.len());
        let mut travelling = Vec::with_capacity(f.members.len());
        for m in &f.members {
            members.push(FormationMember::with_path(arrival_path(&m.path)?));
            travelling.push(m.travelling.iter().map(|id| ids.get(id).copied().ok_or_else(|| format!("A formation poses element {id}, which the description does not have."))).collect::<Result<Vec<_>, String>>()?);
        }
        session.animations_mut().bind_formation_poses(members, travelling);
    }
    // Tracks and bindings.
    let tracks: Vec<BoundTrack> = d.tracks.iter().map(|t| bound_track(t, &d.curves)).collect::<Result<_, _>>()?;
    let track = |i: usize| tracks.get(i).cloned().ok_or_else(|| format!("A binding names track {i}, but the description has {} tracks.", tracks.len()));
    let element = |id: &u32| ids.get(id).copied().ok_or_else(|| format!("A binding names element {id}, which the description does not have."));
    for b in &d.bindings {
        let mut animations = session.animations_mut();
        match b {
            BindingDescription::Track { target, property, track: t, mode } => {
                let target = match target {
                    TargetDescription::Element(id) => BindingTarget::Element(element(id)?),
                    TargetDescription::Layer(name) => BindingTarget::Layer(name.clone()),
                    TargetDescription::Camera => BindingTarget::Camera,
                };
                animations.bind_with_mode(target, *property, track(*t)?, *mode)?;
            }
            BindingDescription::AlongPath { element: id, path, progress, options } => {
                animations.bind_along_path(element(id)?, path, track(*progress)?, *options)?;
            }
            BindingDescription::RollAlongPath { element: id, path, progress, radius, upright_at_progress, orient_to_path } => {
                animations.bind_roll_along_path(element(id)?, path, track(*progress)?, *radius, *upright_at_progress, *orient_to_path)?;
            }
            BindingDescription::Stagger { elements, options } => {
                let list = elements.iter().map(element).collect::<Result<Vec<_>, _>>()?;
                animations.bind_stagger(&list, options.as_ref())?;
            }
            BindingDescription::Train { elements, path, progress, options } => {
                let list = elements.iter().map(element).collect::<Result<Vec<_>, _>>()?;
                animations.bind_train_along_path(&list, path, track(*progress)?, train_options(options, &d.tracks, &d.curves)?)?;
            }
            BindingDescription::SvgPart { element: owner, part, property, track: t } => {
                drop(animations);
                let id = element(owner)?;
                let bound = track(*t)?;
                match session.find_element_mut(id).map(|s| s.kind_mut()) {
                    Some(ShapeKind::Svg(svg)) => match bound {
                        BoundTrack::Float(f) => svg.bind_part(part, *property, f)?,
                        BoundTrack::Point(p) => svg.bind_part_point(part, *property, p)?,
                        _ => return Err(format!("An SVG part binding takes a float or a point track ({property:?} of part '{part}').")),
                    },
                    _ => return Err(format!("Element {owner} is not an SVG element: a part binding drives a part of an SVG document.")),
                }
            }
            BindingDescription::TextAlongPath { text_block, unit, layer, path, progress, options } => {
                drop(animations);
                let id = element(text_block)?;
                let block = match session.find_element(id).and_then(|s| s.as_text_block()) {
                    Some(block) => block.clone(),
                    None => return Err(format!("Element {text_block} is not a text block: text goes along a path from a text block.")),
                };
                session.animations_mut().bind_text_along_path(&block, *unit, layer, path, track(*progress)?, train_options(options, &d.tracks, &d.curves)?)?;
                // C#'s rule: the block is the SOURCE of the pieces and is not drawn itself (in a
                // description it is an element only so that it can be named).
                if let Some(source) = session.find_element_mut(id) {
                    source.set_opacity(0.0);
                }
            }
        }
    }
    // The layer transition: a fixed fraction now, a track's at each frame.
    let mut transition_track = None;
    if let Some(t) = &d.layer_transition {
        match t.progress {
            FractionDescription::Fixed(f) => session.set_layer_transition(&t.outgoing, &t.incoming, t.transition.clone(), f)?,
            FractionDescription::Track(i) => {
                let track = float_track(&d.tracks, &d.curves, i, "The layer transition")?;
                let f = track.evaluate(time).unwrap_or(0.0);
                session.set_layer_transition(&t.outgoing, &t.incoming, t.transition.clone(), f)?;
                transition_track = Some((t.outgoing.clone(), t.incoming.clone(), t.transition.clone(), track));
            }
        }
    }
    // The timeline of the cues.
    let timeline = match &d.timeline {
        Some(t) => {
            let mut timeline = AnimationTimeline::new(t.duration, t.frames_per_second)?;
            for c in &t.cues {
                match (c.easing, curve(c.easing, &d.curves)?) {
                    (EasingDescription::Kind(kind), _) => {
                        timeline.add_cue(&c.name, c.start, c.end, kind)?;
                    }
                    (EasingDescription::Hold, _) => {
                        timeline.add_cue(&c.name, c.start, c.end, EasingKind::Linear)?;
                    }
                    (_, Some(f)) => {
                        timeline.add(TimelineCue::with_curve(&c.name, c.start, c.end, f)?)?;
                    }
                    (_, None) => unreachable!("every other easing has a curve"),
                }
            }
            Some(timeline)
        }
        None => None,
    };
    session.set_safe_area_overlay(d.safe_area_overlay.clone());
    if let Some(o) = &d.debug_overlay {
        let mut overlay = DebugOverlay::new(Some(fonts.clone()), timeline.clone());
        overlay.family_name = o.family_name.clone();
        overlay.corner = o.corner;
        overlay.show_timecode = o.show_timecode;
        overlay.show_frame_number = o.show_frame_number;
        overlay.show_cues = o.show_cues;
        overlay.text_color = o.text_color;
        overlay.plate_color = o.plate_color;
        overlay.set_text_size(o.text_size)?;
        session.set_debug_overlay(Some(overlay));
    }
    let r = &d.render;
    let render_options = SessionRenderOptions { include_background: r.include_background, blend: r.blend, opacity: r.opacity, paint: r.paint.clone(), effects: r.effects, authored_layers: r.authored_layers.clone(), ..SessionRenderOptions::default() };
    Ok(Built { session, ids, particles, transition_track, timeline, render_options })
}

impl Built {
    /// Brings the parts made per frame to `time`: the particle elements, the layer transition.
    pub(crate) fn update(&mut self, time: f64) -> Result<(), String> {
        for slot in &self.particles {
            let now = ParticlesShape::new(&slot.system, time, slot.softness)?;
            match self.session.find_element_mut(slot.id).map(|e| e.kind_mut()) {
                Some(ShapeKind::Particles(p)) => *p = now,
                Some(ShapeKind::Group(g)) => {
                    if let Some(ShapeKind::Particles(p)) = g.get_children_mut().first_mut().map(|c| c.kind_mut()) {
                        *p = now;
                    }
                }
                _ => {}
            }
        }
        if let Some((outgoing, incoming, transition, track)) = &self.transition_track {
            let f = track.evaluate(time).unwrap_or(0.0);
            self.session.set_layer_transition(outgoing, incoming, transition.clone(), f)?;
        }
        Ok(())
    }
}
