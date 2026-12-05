//! `DrawingLottieWarning` and `DrawingLottieWarningKind`: what a loaded document uses that is not
//! drawn, or not drawn as written (the same shape as the `svg` module's warnings).
//!
//! THE KINDS CORRESPOND ONE TO ONE to the managed `DrawingLottieWarningKind` of the VR contract, by
//! NAME (a warning crosses the C interface as its kind's [`name`](DrawingLottieWarningKind::name)):
//! the managed enumeration holds the C# library's kinds (0-19, its numbers) followed by the kinds
//! only this crate raises (20 on, in the order of [`DrawingLottieWarningKind::ALL`]). The managed
//! test suite checks that both lists hold the same names.

/// Why something in a document is not drawn, or not drawn as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DrawingLottieWarningKind {
    /// A text layer (`ty` 5): Lottie text is not drawn. The layer is kept as a null layer, so
    /// layers parented to it still move with it.
    TextLayerNotDrawn,
    /// A layer type that is not drawn (audio, video, image sequence, placeholders, guide,
    /// adjustment, camera, light, data): kept as a null layer when it has a transform, otherwise
    /// removed.
    LayerTypeNotDrawn,
    /// An image layer: the crate decodes and fetches nothing; the draw list carries an
    /// [`Image`](crate::lottie::LottieDrawCommand::Image) record and the application supplies the
    /// pixels, or nothing is drawn.
    ImageNeedsPixels,
    /// A layer blend mode inside a precomposition (only top-level layers' blend modes are
    /// applied), or the "hard mix" mode (17), which has no equivalent: drawn as normal.
    BlendModeIgnored,
    /// A luma (or inverted luma) track matte: applied by the matte's ALPHA.
    LumaMatteApproximated,
    /// A mask whose mode, inversion, opacity or expansion is not applied: every mask is drawn as
    /// a plain clip to the inside of its path, and several masks clip to their intersection.
    MaskApproximated,
    /// Stroke dashes (`d`). Dashes are DRAWN (the crate reads and evaluates them; velato does
    /// not), so this kind is NOT RAISED for what the crate
    /// draws itself (kept so that the managed enumeration keeps its members): raised only if the
    /// crate's reading of a layer could not be matched to velato's model of it (no such document
    /// is known), and then the stroke is drawn solid.
    StrokeDashesIgnored,
    /// An even-odd fill rule (`r` 2). The rule is APPLIED (velato drops it; the crate reads it),
    /// so this kind is NOT RAISED for what the crate
    /// draws itself (kept so that the managed enumeration keeps its members): raised only if the
    /// crate's reading of a layer could not be matched to velato's model of it (no such document
    /// is known), and then the shape is filled non-zero.
    EvenOddFillApproximated,
    /// A gradient fill's or gradient stroke's own opacity (`o`). It is APPLIED (velato fixes it at
    /// full opacity; the crate reads it), so this kind is NOT RAISED for what the crate
    /// draws itself (kept so that the managed enumeration keeps its members): raised only if the
    /// crate's reading of a layer could not be matched to velato's model of it (no such document
    /// is known), and then the gradient is drawn at
    /// full opacity.
    GradientOpacityIgnored,
    /// A radial gradient's highlight (focal point, `h` / `a`): drawn centred.
    GradientHighlightIgnored,
    /// A shape modifier that is not applied (pucker/bloat, merge paths, offset path, twist,
    /// rounded corners, zig zag): the shapes are drawn unmodified.
    ShapeModifierIgnored,
    /// A shape item of an unknown type: removed (it would otherwise stop the file loading).
    UnknownShapeRemoved,
    /// Trim paths "individually" (`m` 2): each path is trimmed on its own ("simultaneously").
    TrimIndividuallyApproximated,
    /// An expression (`x`): the property's keyframes or value are used instead.
    ExpressionIgnored,
    /// A layer effect (`ef`): not applied.
    EffectIgnored,
    /// A layer style (`sy`: drop shadow, stroke, glow ...): not applied.
    LayerStyleIgnored,
    /// Time remapping (`tm`) of a precomposition layer: the precomposition plays at its own
    /// time.
    TimeRemapIgnored,
    /// Motion-path tangents of a position keyframe (`ti` / `to`): the position moves in a
    /// straight line between keyframes (the easing is kept).
    MotionPathApproximated,
    /// Auto-orient (`ao`): the layer is not turned along its motion path.
    AutoOrientIgnored,
    /// A 3D layer (`ddd`) or 3D rotation: drawn flat, rotated about Z only.
    ThreeDimensionalIgnored,
    /// Motion blur (`mb`): not applied.
    MotionBlurIgnored,
    /// A split position (separate X and Y) on a shape group's transform that is animated. It is
    /// DRAWN (velato's importer refuses it there; the crate reads it and gives velato's model its
    /// own split value), so this kind is NOT RAISED for what the crate
    /// draws itself (kept so that the managed enumeration keeps its members): raised only if the
    /// crate's reading of a layer could not be matched to velato's model of it (no such document
    /// is known), and then the first keyframe's position is used.
    SplitPositionApproximated,
    /// Per-dimension easing of a property velato eases with one curve: the first dimension's
    /// curve is used for all.
    EasingApproximated,
    /// A repeater with more copies than the load options allow: limited to that number.
    RepeaterCopiesLimited,
    /// A precomposition that holds itself, directly or through other precompositions: it is
    /// drawn once on each path into it and not entered again inside itself (the layer that would
    /// enter it again draws nothing), instead of being entered without end.
    PrecompositionCycleCut,
}

impl DrawingLottieWarningKind {
    /// Every kind, in the order of the managed enumeration (its values 0, 1, 2 ...).
    pub const ALL: [DrawingLottieWarningKind; 25] = [
        DrawingLottieWarningKind::TextLayerNotDrawn,
        DrawingLottieWarningKind::LayerTypeNotDrawn,
        DrawingLottieWarningKind::ImageNeedsPixels,
        DrawingLottieWarningKind::BlendModeIgnored,
        DrawingLottieWarningKind::LumaMatteApproximated,
        DrawingLottieWarningKind::MaskApproximated,
        DrawingLottieWarningKind::GradientHighlightIgnored,
        DrawingLottieWarningKind::ShapeModifierIgnored,
        DrawingLottieWarningKind::UnknownShapeRemoved,
        DrawingLottieWarningKind::TrimIndividuallyApproximated,
        DrawingLottieWarningKind::ExpressionIgnored,
        DrawingLottieWarningKind::EffectIgnored,
        DrawingLottieWarningKind::LayerStyleIgnored,
        DrawingLottieWarningKind::TimeRemapIgnored,
        DrawingLottieWarningKind::MotionPathApproximated,
        DrawingLottieWarningKind::AutoOrientIgnored,
        DrawingLottieWarningKind::ThreeDimensionalIgnored,
        DrawingLottieWarningKind::MotionBlurIgnored,
        DrawingLottieWarningKind::EasingApproximated,
        DrawingLottieWarningKind::RepeaterCopiesLimited,
        DrawingLottieWarningKind::StrokeDashesIgnored,
        DrawingLottieWarningKind::EvenOddFillApproximated,
        DrawingLottieWarningKind::GradientOpacityIgnored,
        DrawingLottieWarningKind::SplitPositionApproximated,
        DrawingLottieWarningKind::PrecompositionCycleCut,
    ];

    /// The kind's name as it crosses the C interface: the managed enumeration's member name.
    pub fn name(self) -> &'static str {
        match self {
            DrawingLottieWarningKind::TextLayerNotDrawn => "TextLayerNotDrawn",
            DrawingLottieWarningKind::LayerTypeNotDrawn => "LayerTypeNotDrawn",
            DrawingLottieWarningKind::ImageNeedsPixels => "ImageNeedsPixels",
            DrawingLottieWarningKind::BlendModeIgnored => "BlendModeIgnored",
            DrawingLottieWarningKind::LumaMatteApproximated => "LumaMatteApproximated",
            DrawingLottieWarningKind::MaskApproximated => "MaskApproximated",
            DrawingLottieWarningKind::StrokeDashesIgnored => "StrokeDashesIgnored",
            DrawingLottieWarningKind::EvenOddFillApproximated => "EvenOddFillApproximated",
            DrawingLottieWarningKind::GradientOpacityIgnored => "GradientOpacityIgnored",
            DrawingLottieWarningKind::GradientHighlightIgnored => "GradientHighlightIgnored",
            DrawingLottieWarningKind::ShapeModifierIgnored => "ShapeModifierIgnored",
            DrawingLottieWarningKind::UnknownShapeRemoved => "UnknownShapeRemoved",
            DrawingLottieWarningKind::TrimIndividuallyApproximated => "TrimIndividuallyApproximated",
            DrawingLottieWarningKind::ExpressionIgnored => "ExpressionIgnored",
            DrawingLottieWarningKind::EffectIgnored => "EffectIgnored",
            DrawingLottieWarningKind::LayerStyleIgnored => "LayerStyleIgnored",
            DrawingLottieWarningKind::TimeRemapIgnored => "TimeRemapIgnored",
            DrawingLottieWarningKind::MotionPathApproximated => "MotionPathApproximated",
            DrawingLottieWarningKind::AutoOrientIgnored => "AutoOrientIgnored",
            DrawingLottieWarningKind::ThreeDimensionalIgnored => "ThreeDimensionalIgnored",
            DrawingLottieWarningKind::MotionBlurIgnored => "MotionBlurIgnored",
            DrawingLottieWarningKind::SplitPositionApproximated => "SplitPositionApproximated",
            DrawingLottieWarningKind::EasingApproximated => "EasingApproximated",
            DrawingLottieWarningKind::RepeaterCopiesLimited => "RepeaterCopiesLimited",
            DrawingLottieWarningKind::PrecompositionCycleCut => "PrecompositionCycleCut",
        }
    }
}

/// One warning: its kind and a sentence that says what was found and what happens to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DrawingLottieWarning {
    /// The kind.
    pub kind: DrawingLottieWarningKind,
    /// What was found (naming the layer) and what happens to it.
    pub message: String,
}

impl DrawingLottieWarning {
    /// A warning.
    pub fn new(kind: DrawingLottieWarningKind, message: impl Into<String>) -> DrawingLottieWarning {
        DrawingLottieWarning { kind, message: message.into() }
    }
}

/// A deduplicating list of warnings (crate-internal).
#[derive(Clone, Debug, Default)]
pub(crate) struct WarningList {
    pub(crate) items: Vec<DrawingLottieWarning>,
}

impl WarningList {
    pub(crate) fn add(&mut self, kind: DrawingLottieWarningKind, message: impl Into<String>) {
        let w = DrawingLottieWarning::new(kind, message);
        if !self.items.contains(&w) {
            self.items.push(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_is_listed_once_and_crosses_by_its_own_name() {
        let names: Vec<&str> = DrawingLottieWarningKind::ALL.iter().map(|k| k.name()).collect();
        for (i, k) in DrawingLottieWarningKind::ALL.iter().enumerate() {
            assert_eq!(k.name(), format!("{k:?}"), "the name is the member's own");
            assert!(!names[..i].contains(&k.name()), "{k:?} is listed twice");
        }
    }
}
