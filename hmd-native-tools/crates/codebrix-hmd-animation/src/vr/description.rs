//! The DESCRIPTION of a drawing: plain data, `Send + Sync`, made on any thread (by the binary
//! reader of the managed side's "CBDS" blob, or by Rust code directly) and turned into a drawing
//! on the render thread ([`Drawing`](crate::vr::Drawing)). It mirrors the describing surface of
//! the C# contract `CodeBrix.WebGpu.VR.Animation` (a `DrawingSession` with its layers, elements,
//! keyframe tracks and bindings, camera, layer transition, overlays and render options), with
//! the rules of the contract applied:
//!
//! - ELEMENT IDS are the managed side's (`u32`, unique within one description): bindings, staggers
//!   and trains name elements by them, and the drawing answers bounds and outlines by them.
//! - EASING CURVES GIVEN AS FUNCTIONS cross SAMPLED ([`SampledCurve`]: 256 values over 0..1 by
//!   default), linearly interpolated here; per-frame closures (C#'s `Bind(Action<double>)`,
//!   `Func<double, T>` bindings, a custom `Draw`) do not exist in a description.
//! - Functions evaluated ONCE when something is built (an application's arrival order, its
//!   `createResting` / `createTravelling` callbacks) are evaluated on the managed side: what
//!   crosses is their result (an order, one element description per member).
//! - LARGE, SHARED THINGS cross separately as RESOURCES ([`DrawingResources`]: pictures, sprite
//!   sheets, SVG and Lottie documents, brushstroke sets) and are named here by index.
//!
//! CONVENTIONS (the crate's): drawing units are the session's CALIBRATED units
//! ([`DrawingDescription::calibration_size`]), x to the right, y DOWN, origin top-left; the
//! drawing is scaled into the texture it is rendered into as `DrawingSession::get_drawing_rect`
//! maps it (aspect kept, centred). Colours are 8-bit sRGB-ENCODED with STRAIGHT alpha
//! ([`Color`]); the renderer blends in linear light and writes premultiplied colour. Times are
//! seconds of the drawing's own clock. Angles are degrees unless a type says otherwise.

use std::sync::Arc;

use crate::animation::{EasingKind, StepPosition, TrackLoopMode};
use crate::captions::{CaptionStyle, CaptionTrack};
use crate::color::Color;
use crate::drawing_session_blend::SessionBlendMode;
use crate::drawing_session_paint::SessionPaint;
use crate::effects::{DrawingEffects, DrawingFrameOperations, SurfaceFinish};
use crate::geometry::{PointF, RectangleF};
use crate::images::{ImageSource, SpriteSheet};
use crate::layout::DrawingLayout;
use crate::lottie::{DrawingLottie, DrawingLottieAspect, LottiePlayOptions};
use crate::models::{AnimatedProperty, BindingMode, DrawingCamera, DrawingTransform, PathTravelOptions, StaggerOptions, StaggerOrder};
use crate::fills::ShapeFill;
use crate::paths::{PathGeometry, PathStrokeStyle};
use crate::planes::{DrawingNoiseKind, DrawingParticleSystem, DrawingTransition};
use crate::safe_areas::SafeAreaOverlay;
use crate::shapes::{ArrowShapeOptions, BrushStrokeShapeOptions, BrushStrokesOptions, ImageShapeOptions, LineShapeOptions, NoiseShapeOptions, PolylineShapeOptions, RectangleShapeOptions, ShapeOptions, SpriteShapeOptions, TextShapeOptions};
use crate::strokes::BrushStrokeRecord;
use crate::svg::{DrawingSvg, DrawingSvgAspect};
use crate::text::{TextLayoutOptions, TextRunDescriptor, TextShapingMode, TextUnit};

/// The number of samples a function easing curve is turned into when it crosses (C#'s
/// `Func<double, double>` curves): 256 values at t = i / 255, linearly interpolated between them
/// when evaluated. Enough that no eased motion visibly steps at panel sizes (a curve that moves
/// 1000 pixels changes by at most about 4 pixels between samples); a description may carry more.
pub const CURVE_SAMPLES: usize = 256;

/// A whole drawing (C# `DrawingSession` as it describes itself; see the module's text). Replaced
/// WHOLE when the managed side commits a change; the drawing keeps its clock across a
/// replacement.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawingDescription {
    /// The calibrated size of the drawing's units (C# `CalibrationSize`), width and height.
    pub calibration_size: (u32, u32),
    /// The colour under the layers (C# `BackgroundFillColor`); drawn when
    /// [`RenderDescription::include_background`] is set.
    pub background: Color,
    /// The picture drawn over the background colour under the layers, stretched over the drawing
    /// rectangle (C# `BackgroundImage`): an index into the resources' pictures, or none.
    pub background_image: Option<usize>,
    /// The colour a render that clears its surface clears the whole output to before the drawing
    /// (C# `SurfaceClearColor`: what shows outside the drawing rectangle; a VR panel's drawing
    /// clears its texture to it - see [`SessionRenderOptions::clear_surface`](crate::SessionRenderOptions::clear_surface)).
    pub surface_clear: Color,
    /// The whole drawing's opacity, 0..1 (C# `Opacity`).
    pub opacity: f32,
    /// The opacity of every layer's colour, 0..255 (C# `LayerOpacity`).
    pub layer_opacity: u8,
    /// The layers, bottom first.
    pub layers: Vec<LayerDescription>,
    /// Keyframe tracks, named by index by bindings and transitions.
    pub tracks: Vec<TrackDescription>,
    /// Sampled easing curves, named by index by keyframes ([`EasingDescription::Sampled`]).
    pub curves: Vec<SampledCurve>,
    /// Bindings of tracks to properties, paths, staggers and trains, applied in this order.
    pub bindings: Vec<BindingDescription>,
    /// The camera (pan, zoom, roll; C# `Camera`), or none.
    pub camera: Option<DrawingCamera>,
    /// A transition between two layers (C# `SetLayerTransition`), or none.
    pub layer_transition: Option<LayerTransitionDescription>,
    /// The formations (C# `DrawingAnimations.BindFormation` results).
    pub formations: Vec<FormationDescription>,
    /// The safe-area overlay (C# `SafeAreaOverlay`), or none.
    pub safe_area_overlay: Option<SafeAreaOverlay>,
    /// The debug overlay (C# `DebugOverlay`), or none.
    pub debug_overlay: Option<DebugOverlayDescription>,
    /// How the drawing is rendered into its texture (C# `SessionRenderOptions`).
    pub render: RenderDescription,
    /// The timeline the drawing's cues are on (C# `AnimationTimeline`), or none.
    pub timeline: Option<TimelineDescription>,
}

impl Default for DrawingDescription {
    fn default() -> DrawingDescription {
        DrawingDescription {
            calibration_size: (1920, 1080),
            background: Color::from_rgb(0, 0, 0),
            background_image: None,
            surface_clear: Color::TRANSPARENT,
            opacity: 1.0,
            layer_opacity: 255,
            layers: Vec::new(),
            tracks: Vec::new(),
            curves: Vec::new(),
            bindings: Vec::new(),
            camera: None,
            layer_transition: None,
            formations: Vec::new(),
            safe_area_overlay: None,
            debug_overlay: None,
            render: RenderDescription::default(),
            timeline: None,
        }
    }
}

/// How a drawing is rendered into its texture (C# `SessionRenderOptions`, the parts that are
/// plain data).
#[derive(Clone, Debug, PartialEq)]
pub struct RenderDescription {
    /// Draw the background colour under the layers (C# `IncludeBackground`; default true: a
    /// panel shows the whole drawing).
    pub include_background: bool,
    /// The whole drawing's blend mode over what lies under it (default Normal).
    pub blend: SessionBlendMode,
    /// The drawing's opacity at render time, 0..1 (default 1).
    pub opacity: f32,
    /// The paint: as authored, line drawing or flat colours (default as authored).
    pub paint: SessionPaint,
    /// Effects drawn (default true).
    pub effects: bool,
    /// Layers kept as authored under a line or flat paint.
    pub authored_layers: Vec<String>,
}

impl Default for RenderDescription {
    fn default() -> RenderDescription {
        RenderDescription { include_background: true, blend: SessionBlendMode::Normal, opacity: 1.0, paint: SessionPaint::AsAuthored, effects: true, authored_layers: Vec::new() }
    }
}

/// One layer (C# `DrawingLayer`).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerDescription {
    /// The layer's name (unique; bindings and transitions name layers by it).
    pub name: String,
    /// The layer's colour: the colour of its elements that have none of their own.
    pub color: Color,
    /// Opacity 0..1.
    pub opacity: f32,
    /// Shown (C# `IsVisible`).
    pub visible: bool,
    /// How far the layer moves with the camera: 0 not at all (a heads-up layer), 1 fully.
    pub parallax: f32,
    /// The time window the layer is shown in (C# `StartTime` / `EndTime`), seconds.
    pub time_window: (Option<f64>, Option<f64>),
    /// The layer's transform.
    pub transform: DrawingTransform,
    /// The layer's blend mode over the layers under it.
    pub blend: SessionBlendMode,
    /// Blur, glow and shadow of the whole layer.
    pub effects: Option<DrawingEffects>,
    /// Whole-frame operations over the layer's picture (bloom, vignette, tone curve).
    pub frame_operations: Option<DrawingFrameOperations>,
    /// The canvas weave and paint thickness of a painted layer.
    pub surface_finish: Option<SurfaceFinish>,
    /// The layer's mask (C# `DrawingLayer.Mask`), or none.
    pub mask: Option<MaskDescription>,
    /// The layer's picture seen through water (refraction by a ripple field or a height
    /// picture), or none.
    pub refraction: Option<crate::water::WaterRefraction>,
    /// The layer mirrored below a waterline, or none.
    pub reflection: Option<crate::water::WaterReflection>,
    /// Whether the layer's elements take part in safe-area checks.
    pub safe_area_checked: bool,
    /// The elements, drawn in this order.
    pub elements: Vec<ElementDescription>,
}

impl LayerDescription {
    /// A visible layer of this name and colour with nothing in it.
    pub fn new(name: &str, color: Color) -> LayerDescription {
        LayerDescription {
            name: name.to_string(),
            color,
            opacity: 1.0,
            visible: true,
            parallax: 1.0,
            time_window: (None, None),
            transform: DrawingTransform::default(),
            blend: SessionBlendMode::Normal,
            effects: None,
            frame_operations: None,
            surface_finish: None,
            mask: None,
            refraction: None,
            reflection: None,
            safe_area_checked: true,
            elements: Vec::new(),
        }
    }
}

/// A mask (C# `DrawingMask`): the shape that lets the masked content through, as data.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskDescription {
    /// Show the content inside the path (in the masked thing's own units).
    Inside(PathGeometry),
    /// Show the content outside the path.
    Outside(PathGeometry),
    /// Show the content where the named layer is drawn (a matte), by the layer's alpha.
    FromLayer(String),
    /// Show the content where the named layer is NOT drawn (an inverted matte; C# `DrawingMask.FromLayer(layer,
    /// invert: true)`).
    FromLayerInverted(String),
    /// Scale the content by a plane of values 0..1 stretched over a rectangle of the masked thing's units (an alpha
    /// mask; C# `DrawingMask.FromPlaneValues`), or by one minus them when inverted.
    Plane {
        /// The values' width.
        width: u32,
        /// The values' height.
        height: u32,
        /// Width x height values, rows top first.
        values: Arc<[f32]>,
        /// Where the values are stretched to.
        destination: RectangleF,
        /// Keep the content where the values are low.
        invert: bool,
    },
}

/// One element (C# `DrawingShape` and its kinds), with the properties every element has.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementDescription {
    /// The managed side's id of the element (unique within the description; 0 = no id, nothing
    /// can name it).
    pub id: u32,
    /// The element's transform (position, anchor, rotation, scale).
    pub transform: DrawingTransform,
    /// Opacity 0..1.
    pub opacity: f32,
    /// The element's blend mode over what is under it.
    pub blend: SessionBlendMode,
    /// The time window the element is shown in, seconds.
    pub time_window: (Option<f64>, Option<f64>),
    /// Blur, glow and shadow.
    pub effects: Option<DrawingEffects>,
    /// Whether the element takes part in safe-area checks.
    pub safe_area_checked: bool,
    /// A GROUP's mask (C# `DrawingGroup.Mask`), in the group's own units; None for every other kind.
    pub mask: Option<MaskDescription>,
    /// What the element is.
    pub kind: ElementKind,
}

impl ElementDescription {
    /// An element of this kind with the defaults (no id, no transform, opaque, always shown).
    pub fn new(kind: ElementKind) -> ElementDescription {
        ElementDescription { id: 0, transform: DrawingTransform::default(), opacity: 1.0, blend: SessionBlendMode::Normal, time_window: (None, None), effects: None, safe_area_checked: true, mask: None, kind }
    }

    /// The same with a managed-side id.
    pub fn with_id(mut self, id: u32) -> ElementDescription {
        self.id = id;
        self
    }
}

/// What an element is (one variant per C# shape kind that can cross).
#[derive(Clone, Debug, PartialEq)]
pub enum ElementKind {
    /// A line from (x1, y1) to (x2, y2) (C# `LineShape`).
    Line {
        /// Start x, drawing units.
        x1: f32,
        /// Start y, drawing units.
        y1: f32,
        /// End x, drawing units.
        x2: f32,
        /// End y, drawing units.
        y2: f32,
        /// The kind's options (as the C# type has them).
        options: LineShapeOptions,
    },
    /// An arrow from (x1, y1) to its head at (x2, y2) (C# `ArrowShape`).
    Arrow {
        /// Start x, drawing units.
        x1: f32,
        /// Start y, drawing units.
        y1: f32,
        /// End x, drawing units.
        x2: f32,
        /// End y, drawing units.
        y2: f32,
        /// The kind's options (as the C# type has them).
        options: ArrowShapeOptions,
    },
    /// A circle (C# `CircleShape`).
    Circle {
        /// The centre, drawing units.
        center: PointF,
        /// Radius, drawing units.
        radius: f32,
        /// The kind's options (as the C# type has them).
        options: ShapeOptions,
        /// A gradient or colour fill replacing the options' fill colour (C#'s fill overloads), or none.
        fill: Option<ShapeFill>,
    },
    /// An ellipse (C# `EllipseShape`).
    Ellipse {
        /// The centre, drawing units.
        center: PointF,
        /// Horizontal radius, drawing units.
        radius_x: f32,
        /// Vertical radius, drawing units.
        radius_y: f32,
        /// The kind's options (as the C# type has them).
        options: ShapeOptions,
        /// A gradient or colour fill replacing the options' fill colour (C#'s fill overloads), or none.
        fill: Option<ShapeFill>,
    },
    /// A rectangle with optionally rounded corners (C# `RectangleShape`).
    Rectangle {
        /// The rectangle, drawing units.
        rect: RectangleF,
        /// The kind's options (as the C# type has them).
        options: RectangleShapeOptions,
        /// A gradient or colour fill replacing the options' fill colour (C#'s fill overloads), or none.
        fill: Option<ShapeFill>,
    },
    /// A polyline or polygon (C# `PolylineShape`).
    Polyline {
        /// The points, drawing units.
        points: Vec<PointF>,
        /// The kind's options (as the C# type has them).
        options: PolylineShapeOptions,
        /// A gradient or colour fill replacing the options' fill colour (C#'s fill overloads), or none.
        fill: Option<ShapeFill>,
    },
    /// A path (C# `PathShape`).
    Path {
        /// The path.
        geometry: PathGeometry,
        /// The stroke (width, caps, joins, dashes, sketching, width mode), or none.
        stroke: Option<PathStrokeStyle>,
        /// The stroke's colour (None: the layer's).
        stroke_color: Option<Color>,
        /// A plain fill colour, or none.
        fill_color: Option<Color>,
        /// A gradient fill, or none.
        fill: Option<ShapeFill>,
        /// Trim start, end and offset (fractions of the length; draw-on), (0, 1, 0) for the whole.
        trim: (f32, f32, f32),
        /// A morph between two paths (C# `PathShape(PathMorph, fraction, ...)`; `geometry` is its first path), or
        /// none.
        morph: Option<MorphDescription>,
    },
    /// One line of text, its anchor on the baseline (C# `TextShape`).
    Text {
        /// The text.
        text: String,
        /// Where the text starts, on its first baseline, drawing units.
        origin: PointF,
        /// The em size, drawing units.
        size: f32,
        /// The kind's options (as the C# type has them).
        options: TextShapeOptions,
        /// A gradient or colour fill replacing the options' fill colour (C#'s fill overloads), or none.
        fill: Option<ShapeFill>,
        /// Where the glyphs come from (C# `TextShape.Shaping`; default whole paragraph).
        shaping: TextShapingMode,
    },
    /// A laid-out text block (C# `TextBlockShape` from `LayoutText`): laid out here, with the same
    /// engine that measures for the managed side.
    TextBlock {
        /// The runs of text, each with its own font, size and colour.
        runs: Vec<TextRunDescriptor>,
        /// The layout options (width, alignment, trimming, ...).
        layout: TextLayoutOptions,
        /// Where the text starts, on its first baseline, drawing units.
        origin: PointF,
        /// The colour (None: the layer's); for an outlined block, the outline's colour.
        color: Option<Color>,
        /// An outline, a gradient fill and a reveal (typewriter) of the block (C# `TextBlockShape`'s stroke
        /// constructor, fill constructor and `RevealUnit` / `RevealCount` / `RevealSoftness`), or None for a plain
        /// block in `color`.
        look: Option<TextBlockLook>,
        /// The shaping mode it is laid out with (C# `TextLayoutOptions.Shaping`; default whole paragraph).
        shaping: TextShapingMode,
    },
    /// A picture (C# `ImageShape`): `image` indexes [`DrawingResources::images`].
    Image {
        /// Index into the resources' pictures.
        image: usize,
        /// Where it is drawn, drawing units.
        destination: RectangleF,
        /// The kind's options (as the C# type has them).
        options: ImageShapeOptions,
    },
    /// A sprite (C# `SpriteShape`): `sheet` indexes [`DrawingResources::sprite_sheets`].
    Sprite {
        /// Index into the resources' sprite sheets.
        sheet: usize,
        /// Where it is drawn, drawing units.
        destination: RectangleF,
        /// The kind's options (as the C# type has them).
        options: SpriteShapeOptions,
    },
    /// Noise drawn per pixel (C# `NoiseShape`).
    Noise {
        /// The rectangle, drawing units.
        rect: RectangleF,
        /// The noise kind.
        kind: DrawingNoiseKind,
        /// The noise seed.
        seed: i64,
        /// Cycles per drawing unit.
        frequency: f32,
        /// The kind's options (as the C# type has them).
        options: NoiseShapeOptions,
    },
    /// A particle system drawn at the drawing's time (C# `DrawParticles`): evaluated again at
    /// every frame's time.
    Particles {
        /// The particle system (a pure function of time).
        system: DrawingParticleSystem,
        /// Edge softness of the dots (None: the default).
        softness: Option<f32>,
        /// C# `ParticleEdgeMode.Falloff`: the dots are composited over each other first and the result drawn once,
        /// so the element's opacity and blend apply to the whole (made a group natively). The dot itself is the same
        /// in both modes natively: the GPU shades every dot per output pixel with exactly the falloff formula (held
        /// to 1 - softness of the radius, linear to the edge, the rim anti-aliased over one pixel).
        falloff: bool,
    },
    /// A group of elements (C# `DrawingGroup`), with its content colour.
    Group {
        /// The colour (None: the layer's).
        color: Option<Color>,
        /// The group's elements.
        children: Vec<ElementDescription>,
    },
    /// One brushstroke (C# `BrushStrokeShape`).
    BrushStroke {
        /// The centre, drawing units.
        center: PointF,
        /// Length, drawing units.
        length: f32,
        /// Width, drawing units.
        width: f32,
        /// Degrees, clockwise.
        angle: f32,
        /// The kind's options (as the C# type has them).
        options: BrushStrokeShapeOptions,
        /// A gradient fill instead of the colour (C#'s fill constructor), or none.
        fill: Option<ShapeFill>,
        /// How much is painted, 0..1 from the first tip (C# `Progress`; the resting value when a
        /// `Progress` binding drives it).
        progress: f32,
    },
    /// A set of brushstrokes drawn in one GPU draw (C# `BrushStrokesShape`): `set` indexes
    /// [`DrawingResources::stroke_sets`].
    BrushStrokes {
        /// Index into the resources' stroke sets.
        set: usize,
        /// The kind's options (as the C# type has them).
        options: BrushStrokesOptions,
        /// The brush tips (C# `Tips`): an index into [`DrawingResources::tips`], or none.
        tips: Option<usize>,
        /// The anchors the records' anchor indexes name (C# `Anchors`).
        anchors: Vec<AnchorDescription>,
        /// Colours picked from a picture (C# `Pickup`), or none (each record's own colour).
        pickup: Option<PickupDescription>,
        /// A stroke-level transition between two sets (C# `BrushStrokesShape.Morph`), or none.
        transition: Option<StrokeTransitionDescription>,
    },
    /// An SVG document (C# `DrawSvg`): `document` indexes [`DrawingResources::svgs`].
    Svg {
        /// Index into the resources' documents of this kind.
        document: usize,
        /// Where it is drawn, drawing units.
        destination: RectangleF,
        /// How the document is fitted into the destination.
        aspect: DrawingSvgAspect,
        /// The shape's settings, clock, part overrides and pictures (C# `DrawingSvgShape`'s properties).
        view: SvgViewDescription,
    },
    /// A Lottie animation (C# `DrawLottie`): `document` indexes [`DrawingResources::lotties`].
    Lottie {
        /// Index into the resources' documents of this kind.
        document: usize,
        /// Where it is drawn, drawing units.
        destination: RectangleF,
        /// How the document is fitted into the destination.
        aspect: DrawingLottieAspect,
        /// The kind's options (as the C# type has them).
        options: LottiePlayOptions,
        /// The pictures of the document's image assets, by asset id (C#'s `SetImage` pictures and the assets
        /// embedded as `data:` URLs, decoded on the managed side): indexes into [`DrawingResources::images`].
        images: Vec<(String, usize)>,
    },
    /// A coloured ownership map (C# `OwnershipShape`): the map's owner numbers and a colour per element.
    Ownership {
        /// The map's width and height, pixels.
        size: (u32, u32),
        /// One owner per pixel, rows top first: -1 nobody, else an element index.
        owners: Arc<[i32]>,
        /// The map's element count.
        elements: usize,
        /// One colour per element.
        colors: Vec<Color>,
        /// Where the map is drawn, drawing units.
        destination: RectangleF,
        /// The unowned colour and the seams.
        options: crate::shapes::OwnershipShapeOptions,
    },
    /// Burned-in captions (C# `DrawCaptions`).
    Captions {
        /// The captions' cues.
        track: CaptionTrack,
        /// Where the captions are placed (None: against the frame).
        layout: Option<DrawingLayout>,
        /// The caption style (None: the default).
        style: Option<CaptionStyle>,
        /// What a position against the safe area is measured against (C# `CaptionStyle.Placement`: its default,
        /// the layout's safe area, crosses as [`CaptionPlacement::SafeAreaGuide`](crate::captions::CaptionPlacement)
        /// of that rectangle).
        placement: crate::captions::CaptionPlacement,
    },
}

/// A placed SVG document's settings beyond its document, destination and fit (C# `DrawingSvgShape`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgViewDescription {
    /// The rectangle of the document fitted into the destination (C# `Source`), or none (the document's box).
    pub source: Option<RectangleF>,
    /// Clips to the fitted document box (C# `ClipToDocument`).
    pub clip_to_document: bool,
    /// Plays the document's own animations (C# `PlayDocumentAnimations`).
    pub play: bool,
    /// The shape's own clock time when the application set `Time` (the clock taken from the session), or none: the
    /// drawing's clock (C#'s default, and `BindDocumentAnimations`).
    pub clock: Option<f64>,
    /// C# `DocumentTimeOffset`.
    pub time_offset: f64,
    /// C# `DocumentTimeScale`.
    pub time_scale: f64,
    /// C# `LoopDocumentAnimations`.
    pub looped: bool,
    /// C# `DocumentTimeHold`.
    pub hold: Option<f64>,
    /// The parts' resting overrides (C# `Parts`), by element id.
    pub parts: Vec<SvgPartOverrideDescription>,
    /// The pictures of the document's `<image>` elements, by the `href` as written (a `data:` URL decoded on the
    /// managed side, or an external reference it resolved): indexes into [`DrawingResources::images`].
    pub images: Vec<(String, usize)>,
}

impl Default for SvgViewDescription {
    fn default() -> SvgViewDescription {
        SvgViewDescription { source: None, clip_to_document: false, play: true, clock: None, time_offset: 0.0, time_scale: 1.0, looped: false, hold: None, parts: Vec::new(), images: Vec::new() }
    }
}

/// One SVG part's override (C# `DrawingSvgPart`).
#[derive(Clone, Debug, PartialEq)]
pub struct SvgPartOverrideDescription {
    /// The part's element id.
    pub id: String,
    /// Translation, document units.
    pub translation: PointF,
    /// Degrees.
    pub rotation: f32,
    /// Horizontal scale.
    pub scale_x: f32,
    /// Vertical scale.
    pub scale_y: f32,
    /// The point rotation and scale turn about, document units (None: the part's centre).
    pub pivot: Option<PointF>,
    /// 0..1.
    pub opacity: f32,
    /// Shown.
    pub visible: bool,
    /// Trim start, 0..1.
    pub trim_start: f32,
    /// Trim end, 0..1.
    pub trim_end: f32,
}

/// A path morph (C# `PathMorph`): the path it ends at, its samples per contour (0: by length) and the fraction.
#[derive(Clone, Debug, PartialEq)]
pub struct MorphDescription {
    /// The path at fraction 1.
    pub to: PathGeometry,
    /// Samples per contour (C#'s `samplesPerContour`; 0 = from the contours' lengths).
    pub samples: usize,
    /// The fraction (C# `MorphFraction`; the resting value under a binding).
    pub fraction: f32,
}

/// How a text block is painted beyond a plain colour (see [`ElementKind::TextBlock`]).
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlockLook {
    /// The outline (C#'s stroke constructor), or none.
    pub stroke: Option<PathStrokeStyle>,
    /// The fill colour of an outlined block, or none.
    pub fill_color: Option<Color>,
    /// A gradient fill, or none.
    pub fill: Option<ShapeFill>,
    /// What the reveal counts: characters, words or lines.
    pub reveal_unit: TextUnit,
    /// How many units are shown (infinity: all).
    pub reveal_count: f32,
    /// The soft edge of the reveal, in units.
    pub reveal_softness: f32,
    /// The range of the layout's clusters drawn (a piece of another block: C#'s requested first and count, resolved
    /// against the layout); (0, -1) for the whole block.
    pub clusters: (i64, i64),
    /// Where the outline lies: centred on the glyph outline (the default) or outside it only.
    pub stroke_placement: crate::text::TextStrokePlacement,
    /// The outline drawn around the glyphs' merged shapes (no lines where their contours overlap).
    pub merge_overlaps: bool,
}

/// A keyframe track (C# `KeyframeTrack<T>`): its kind, loop mode and keys.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackDescription {
    /// The kind of value.
    pub kind: TrackKind,
    /// What happens past the last key.
    pub loop_mode: TrackLoopMode,
    /// The keys, in time order.
    pub keys: Vec<KeyDescription>,
}

/// The value kind of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrackKind {
    /// On / off (value\[0\] >= 0.5).
    Bool,
    /// One number (value\[0\]).
    Float,
    /// A point (value\[0\], value\[1\]).
    Point,
    /// A colour: value\[0..4\] = red, green, blue, alpha, 0..255 (sRGB-encoded, straight).
    Color,
}

/// One keyframe (C# `Keyframe<T>`): the value as four numbers (see [`TrackKind`]) and the easing
/// of the segment that ARRIVES at this key (C#'s rule: the later key's easing decides; the first
/// key's easing is not used).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyDescription {
    /// Seconds.
    pub time: f64,
    /// The value (see [`TrackKind`]).
    pub value: [f32; 4],
    /// The easing of the segment from the previous key to this one.
    pub easing: EasingDescription,
}

/// How a segment eases.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EasingDescription {
    /// A named easing (C# `EasingKind`).
    Kind(EasingKind),
    /// A HOLD key: the previous value is kept until this key's time, then it jumps (C#
    /// `AddHold`).
    Hold,
    /// A CSS cubic Bezier (x1, y1, x2, y2) (C# `CubicBezierEasing`).
    CubicBezier(f64, f64, f64, f64),
    /// CSS steps (C# `Easing.Steps(count, position)`).
    Steps(i32, StepPosition),
    /// A function curve sampled on the managed side: indexes [`DrawingDescription::curves`].
    Sampled(usize),
}

/// An easing function sampled at evenly spaced t over 0..1 (the first sample at t = 0, the last
/// at t = 1); evaluated by linear interpolation between samples. At least two samples.
#[derive(Clone, Debug, PartialEq)]
pub struct SampledCurve {
    /// The samples.
    pub samples: Arc<[f32]>,
}

impl SampledCurve {
    /// Samples a function at [`CURVE_SAMPLES`] points (what the managed side does with a C#
    /// `Func<double, double>`).
    pub fn sample(curve: impl Fn(f64) -> f64) -> SampledCurve {
        let n = CURVE_SAMPLES;
        SampledCurve { samples: (0..n).map(|i| curve(i as f64 / (n - 1) as f64) as f32).collect() }
    }

    /// The curve at `t` (clamped to 0..1), linearly interpolated.
    pub fn evaluate(&self, t: f64) -> f64 {
        let s = &self.samples;
        if s.is_empty() {
            return t.clamp(0.0, 1.0);
        }
        if s.len() == 1 {
            return f64::from(s[0]);
        }
        let x = t.clamp(0.0, 1.0) * (s.len() - 1) as f64;
        let i = (x.floor() as usize).min(s.len() - 2);
        let f = x - i as f64;
        f64::from(s[i]) + (f64::from(s[i + 1]) - f64::from(s[i])) * f
    }
}

/// What a binding drives.
#[derive(Clone, Debug, PartialEq)]
pub enum TargetDescription {
    /// An element, by its managed-side id.
    Element(u32),
    /// A layer, by name.
    Layer(String),
    /// The camera.
    Camera,
}

/// A binding (C# `DrawingAnimations.Bind...`), its kinds as they cross.
#[derive(Clone, Debug, PartialEq)]
pub enum BindingDescription {
    /// A track bound to a property (C# `Bind(target, property, track)`, with C#'s binding mode).
    Track {
        /// What is driven.
        target: TargetDescription,
        /// The property driven.
        property: AnimatedProperty,
        /// The track, by index.
        track: usize,
        /// How the value combines with the base value.
        mode: BindingMode,
    },
    /// An element moved along a path by a progress track (C# `BindAlongPath`).
    AlongPath {
        /// The element, by its managed-side id.
        element: u32,
        /// The path.
        path: PathGeometry,
        /// The progress track (fractions of the path's length), by index.
        progress: usize,
        /// The kind's options (as the C# type has them).
        options: PathTravelOptions,
    },
    /// An element rolled along a path (C# `BindRollAlongPath`).
    RollAlongPath {
        /// The element, by its managed-side id.
        element: u32,
        /// The path.
        path: PathGeometry,
        /// The progress track (fractions of the path's length), by index.
        progress: usize,
        /// Radius, drawing units.
        radius: f32,
        /// The progress at which the element stands upright (None: at the start).
        upright_at_progress: Option<f32>,
        /// The element turns with the path's direction.
        orient_to_path: bool,
    },
    /// Elements staggered (C# `BindStagger`).
    Stagger {
        /// The elements, by their managed-side ids.
        elements: Vec<u32>,
        /// The kind's options (as the C# type has them).
        options: Option<StaggerOptions>,
    },
    /// Elements as a train along a path (C# `BindTrainAlongPath`).
    Train {
        /// The elements, by their managed-side ids.
        elements: Vec<u32>,
        /// The path.
        path: PathGeometry,
        /// The progress track (fractions of the path's length), by index.
        progress: usize,
        /// The kind's options (as the C# type has them).
        options: TrainOptionsDescription,
    },
    /// A track bound to a part of an SVG element (C# `DrawingSvgShape.BindPart`).
    SvgPart {
        /// The SVG element, by its managed-side id.
        element: u32,
        /// The part's element id in the document.
        part: String,
        /// The property: Rotation, Scale, ScaleX, ScaleY, Opacity, TrimStart, TrimEnd (float tracks) or Position,
        /// Anchor, Scale (point tracks).
        property: AnimatedProperty,
        /// The track, by index.
        track: usize,
    },
    /// A text block's pieces sent along a path, added to `layer` (C# `BindTextAlongPath`); the
    /// text block element itself is the pieces' source and is not drawn.
    TextAlongPath {
        /// The text block element, by its managed-side id.
        text_block: u32,
        /// The pieces: characters, words or lines.
        unit: TextUnit,
        /// The layer the pieces are added to.
        layer: String,
        /// The path.
        path: PathGeometry,
        /// The progress track (fractions of the path's length), by index.
        progress: usize,
        /// The kind's options (as the C# type has them).
        options: TrainOptionsDescription,
    },
}

/// The options of a train along a path (C# `PathTrainOptions`), its float tracks by index.
#[derive(Clone, Debug, PartialEq)]
pub struct TrainOptionsDescription {
    /// Distance between neighbouring cars, drawing units.
    pub spacing: f32,
    /// A float track scaling the spacing over the progress, by index.
    pub spacing_scale: Option<usize>,
    /// Seconds between neighbouring cars' starts.
    pub stagger: f64,
    /// The order the cars go in.
    pub order: StaggerOrder,
    /// Cars turn with the path's direction.
    pub orient_to_path: bool,
    /// Degrees added to each car's rotation.
    pub rotation_offset: f32,
    /// Cars go on past the path's ends along its end tangents.
    pub extend_beyond_ends: bool,
    /// Rolling radius (0: no rolling).
    pub roll_radius: f32,
    /// Each car rolls on its line's baseline (text).
    pub roll_on_baseline: bool,
    /// The progress at which a rolling car stands upright.
    pub upright_at_progress: f32,
    /// A float track scaling cars along the path, by index.
    pub scale_along_path: Option<usize>,
    /// A float track fading cars along the path, by index.
    pub opacity_along_path: Option<usize>,
    /// Cars are placed by their centres.
    pub anchor_at_center: bool,
    /// Each car's copy of the path ends where it sits (text along a path).
    pub settle_in_place: bool,
}

impl Default for TrainOptionsDescription {
    fn default() -> TrainOptionsDescription {
        let d = crate::models::PathTrainOptions::default();
        TrainOptionsDescription { spacing: d.spacing, spacing_scale: None, stagger: d.stagger, order: d.order, orient_to_path: d.orient_to_path, rotation_offset: d.rotation_offset, extend_beyond_ends: d.extend_beyond_ends, roll_radius: d.roll_radius, roll_on_baseline: d.roll_on_baseline, upright_at_progress: d.upright_at_progress, scale_along_path: None, opacity_along_path: None, anchor_at_center: d.anchor_at_center, settle_in_place: d.settle_in_place }
    }
}

/// A transition between two layers (C# `SetLayerTransition`).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerTransitionDescription {
    /// The layer going.
    pub outgoing: String,
    /// The layer coming.
    pub incoming: String,
    /// The transition.
    pub transition: DrawingTransition,
    /// Its progress: a fixed fraction, or a float track (index) evaluated at the drawing's time.
    pub progress: FractionDescription,
}

/// A fraction that is fixed or follows a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FractionDescription {
    /// A fixed value 0..1.
    Fixed(f32),
    /// A float track, by index.
    Track(usize),
}

/// A formation as it crosses (C# `BindFormation`): its elements are ordinary elements of their layers (C#'s
/// callbacks made them and put them there, each resting element shown from its member's arrival and each
/// travelling element shown while its member travels, by their time windows); what crosses here is how each
/// member's travelling elements are posed while it travels.
#[derive(Clone, Debug, PartialEq)]
pub struct FormationDescription {
    /// The members that travel (a member that only appears has nothing to pose).
    pub members: Vec<FormationMemberDescription>,
}

/// One travelling formation member: its way in and the elements posed along it.
#[derive(Clone, Debug, PartialEq)]
pub struct FormationMemberDescription {
    /// The member's way in (C# `IArrivalPath`).
    pub path: ArrivalPathDescription,
    /// The travelling elements, by their managed-side ids: each gets the path's pose as its whole transform while the
    /// member travels (C# `FormationElements` sets `Transform = pose`).
    pub travelling: Vec<u32>,
}

/// A way in (C# `IArrivalPath`): the library's own paths by their parameters (exact), an application's path sampled.
#[derive(Clone, Debug, PartialEq)]
pub enum ArrivalPathDescription {
    /// C# `StraightArrival`.
    Straight {
        /// Where it starts.
        start: crate::formations::FormationPose,
        /// Where it rests.
        target: crate::formations::FormationPose,
        /// Seconds.
        start_time: f64,
        /// Seconds.
        arrival_time: f64,
        /// The easing of the travel.
        easing: EasingKind,
    },
    /// C# `CurvedArrival`.
    Curved {
        /// Where it starts.
        start: crate::formations::FormationPose,
        /// Where it rests.
        target: crate::formations::FormationPose,
        /// Seconds.
        start_time: f64,
        /// Seconds.
        arrival_time: f64,
        /// Bend and easing.
        options: crate::formations::CurvedArrivalOptions,
    },
    /// C# `SpiralArrival`.
    Spiral {
        /// Where it rests.
        target: crate::formations::FormationPose,
        /// Seconds.
        start_time: f64,
        /// Seconds.
        arrival_time: f64,
        /// The spiral's starting radius.
        start_radius: f32,
        /// Angle, turns, scale, spin and easing.
        options: crate::formations::SpiralArrivalOptions,
    },
    /// C# `SwayingFallArrival`: the parameters its random draws gave (sink speed, sway, swing period, bob, rock, spin,
    /// flip rate, flip phase, drift, flutter, flutter rate, phase) and its air offset (an application function of the
    /// time, sampled between the start and the arrival).
    SwayingFall {
        /// Where it rests.
        target: crate::formations::FormationPose,
        /// Seconds.
        start_time: f64,
        /// Seconds.
        arrival_time: f64,
        /// The twelve parameters in the order named above.
        parameters: [f64; 12],
        /// The air offset sampled at evenly spaced times from the start to the arrival, or none.
        air_offset: Option<Arc<[f64]>>,
    },
    /// An application's path (C# code implementing `IArrivalPath`), sampled: poses at evenly spaced times from the
    /// start to the arrival, linearly interpolated (rotation included).
    Sampled {
        /// Seconds.
        start_time: f64,
        /// Seconds.
        arrival_time: f64,
        /// The poses (at least two).
        poses: Vec<crate::formations::FormationPose>,
    },
}

/// The debug overlay as data (C# `DebugOverlay`): drawn with the drawing's fonts and timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct DebugOverlayDescription {
    /// The family; None for the first registered font.
    pub family_name: Option<String>,
    /// The corner it is drawn in.
    pub corner: crate::rendering::DebugOverlayCorner,
    /// Show the time.
    pub show_timecode: bool,
    /// Show "frame N / COUNT" (needs the drawing's timeline).
    pub show_frame_number: bool,
    /// Show the active cues (needs the drawing's timeline).
    pub show_cues: bool,
    /// Text size, drawing units.
    pub text_size: f32,
    /// The text colour.
    pub text_color: Color,
    /// The plate's colour (its alpha its opacity).
    pub plate_color: Color,
}

/// The timeline of a drawing's cues (C# `AnimationTimeline`).
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineDescription {
    /// Seconds.
    pub duration: f64,
    /// Frames per second (timecodes and frame numbers).
    pub frames_per_second: f64,
    /// The cues.
    pub cues: Vec<CueDescription>,
}

/// One cue (C# `TimelineCue`): a named stretch of time, or a marker when start = end.
#[derive(Clone, Debug, PartialEq)]
pub struct CueDescription {
    /// The name, reported when the drawing's time enters and leaves the cue.
    pub name: String,
    /// Seconds.
    pub start: f64,
    /// Seconds.
    pub end: f64,
    /// The cue's easing of its progress.
    pub easing: EasingDescription,
}

/// The large, shared things a description names by index (they cross separately, once, and
/// are kept by the managed side's handles).
#[derive(Clone, Debug, Default)]
pub struct DrawingResources {
    /// Pictures (decoded on the managed side).
    pub images: Vec<ImageSource>,
    /// Sprite sheets.
    pub sprite_sheets: Vec<SpriteSheet>,
    /// SVG documents (parsed here, from their text).
    pub svgs: Vec<Arc<DrawingSvg>>,
    /// Lottie documents (parsed here, from their JSON).
    pub lotties: Vec<Arc<DrawingLottie>>,
    /// Brushstroke sets: the records (tens of thousands cross as one array) and their options.
    pub stroke_sets: Vec<StrokeSetResource>,
    /// Brush tips (C# `BrushTips`: every tip's mip levels as C# made them).
    pub tips: Vec<TipsResource>,
}

/// Brush tips as they cross (C# `BrushTips`): the tips' size, their count and every mip level's
/// texels (two bytes each: coverage, height) as the managed side made them; made into the
/// crate's [`BrushTips`](crate::strokes::BrushTips) on the render thread.
#[derive(Clone, Debug, PartialEq)]
pub struct TipsResource {
    /// Width and height of a tip at level 0, texels (powers of two).
    pub size: (u32, u32),
    /// The number of tips.
    pub count: u32,
    /// The levels, from `size` down to 1 x 1.
    pub levels: Arc<[Vec<u8>]>,
}

/// A brushstroke set as it crosses: its records, shared, and the strokes' own weights (C#
/// `BrushStrokeSet.WithOwnWeights`) when the set has them.
#[derive(Clone, Debug)]
pub struct StrokeSetResource {
    /// The records.
    pub records: Arc<[BrushStrokeRecord]>,
    /// One weight 0..1 per record (C# keeps them as bytes, 255 = 1), or none.
    pub own_weights: Option<Arc<[f32]>>,
}

/// An anchor of a stroke set (C# `StrokeAnchor`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnchorDescription {
    /// A fixed transform (C# `StrokeAnchor.Fixed`).
    Fixed(DrawingTransform),
    /// The current transform of the element with this managed-side id (C#
    /// `StrokeAnchor.FollowElement`).
    FollowElement(u32),
}

/// Colours picked from a picture (C# `StrokePickup` with a `StrokeColorSource`): the source is a
/// picture of the resources (C#'s source is a snapshot of pixels: a picture, raw RGBA or a session
/// rendered once).
#[derive(Clone, Debug, PartialEq)]
pub struct PickupDescription {
    /// Index into [`DrawingResources::images`].
    pub source: usize,
    /// Where the picture lies in the set's coordinates.
    pub place: RectangleF,
    /// Samples along each stroke (1, 3 or 5).
    pub taps: u32,
    /// 0 = the picked colour .. 1 = the record's own colour.
    pub own_weight: f32,
    /// A palette and broken colour applied to the picked colour, or none.
    pub rules: Option<crate::painting::ColorRules>,
}

/// A stroke-level transition between two stroke sets (C# `BrushStrokesShape.Morph(morph, options,
/// spreadOrder, spread)`): the pairs C# made (`BrushStrokeMorph.Pair`) and each slot's delay under
/// a spread (C# ranks the slots by its arrival order, application code that runs once), at a
/// fraction.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeTransitionDescription {
    /// The set the transition starts from: index into [`DrawingResources::stroke_sets`].
    pub from: usize,
    /// The set it ends at: index into [`DrawingResources::stroke_sets`].
    pub to: usize,
    /// The pairs (C# `StrokePair`): (from record, to record), either side none for a stroke that
    /// leaves or arrives.
    pub pairs: Vec<(Option<u32>, Option<u32>)>,
    /// The morph's seed (C# `BrushStrokeMorph.Seed`).
    pub seed: i64,
    /// The spread (0 = every pair moves together).
    pub spread: f32,
    /// Each slot's delay 0..1 under the spread (empty when the spread is 0).
    pub delays: Vec<f32>,
    /// The fraction 0..1 (C# `MorphFraction`; the resting value when a binding drives it).
    pub fraction: f32,
}
