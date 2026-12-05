namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>Why something in a Lottie document is not drawn, or not drawn as written.</summary>
public enum DrawingLottieWarningKind
{
    /// <summary>A text layer ("ty" 5): Lottie text is not drawn. The layer is kept as a null layer, so layers parented to it still move with it.</summary>
    TextLayerNotDrawn = 0,

    /// <summary>
    /// A layer type that is not drawn (audio, video, image sequence, placeholders, guide, adjustment,
    /// camera, light, data): kept as a null layer when it has a transform, otherwise removed; or a
    /// solid-colour layer that cannot be read or is switched off by the load options.
    /// </summary>
    LayerTypeNotDrawn = 1,

    /// <summary>
    /// An image layer whose picture the application supplies (<see cref="DrawingLottieShape.SetImage"/>);
    /// without it nothing is drawn. Not reported for an image embedded in the document as a
    /// <c>data:</c> URL that could be decoded.
    /// </summary>
    ImageNeedsPixels = 2,

    /// <summary>A layer blend mode inside a precomposition (only top-level layers' blend modes are applied), or the "hard mix" mode (17), which has no equivalent: drawn as normal.</summary>
    BlendModeIgnored = 3,

    /// <summary>A luma (or inverted luma) track matte: applied by the matte's ALPHA.</summary>
    LumaMatteApproximated = 4,

    /// <summary>A mask whose mode, inversion, opacity or expansion is not applied: every mask is drawn as a plain clip to the inside of its path, and several masks clip to their intersection.</summary>
    MaskApproximated = 5,

    /// <summary>A radial gradient's highlight (focal point, "h" / "a"): drawn centred.</summary>
    GradientHighlightIgnored = 6,

    /// <summary>A shape modifier that is not applied (pucker/bloat, merge paths, offset path, twist, rounded corners, zig zag): the shapes are drawn unmodified.</summary>
    ShapeModifierIgnored = 7,

    /// <summary>A shape item of an unknown type: removed.</summary>
    UnknownShapeRemoved = 8,

    /// <summary>Trim paths "individually" ("m" 2): each path is trimmed on its own ("simultaneously").</summary>
    TrimIndividuallyApproximated = 9,

    /// <summary>An expression ("x"): the property's keyframes or value are used instead.</summary>
    ExpressionIgnored = 10,

    /// <summary>A layer effect ("ef"): not applied.</summary>
    EffectIgnored = 11,

    /// <summary>A layer style ("sy": drop shadow, stroke, glow ...): not applied.</summary>
    LayerStyleIgnored = 12,

    /// <summary>Time remapping ("tm") of a precomposition layer: the precomposition plays at its own time.</summary>
    TimeRemapIgnored = 13,

    /// <summary>Motion-path tangents of a position keyframe ("ti" / "to"): the position moves in a straight line between keyframes (the easing is kept).</summary>
    MotionPathApproximated = 14,

    /// <summary>Auto-orient ("ao"): the layer is not turned along its motion path.</summary>
    AutoOrientIgnored = 15,

    /// <summary>A 3D layer ("ddd") or 3D rotation: drawn flat, rotated about Z only.</summary>
    ThreeDimensionalIgnored = 16,

    /// <summary>Motion blur ("mb"): not applied.</summary>
    MotionBlurIgnored = 17,

    /// <summary>Easing that differs per dimension of one property: the first dimension's curve is used for all.</summary>
    EasingApproximated = 18,

    /// <summary>A repeater with more copies than the load options allow (<see cref="DrawingLottieOptions.MaxRepeaterCopies"/>): limited to that number.</summary>
    RepeaterCopiesLimited = 19,

    // The kinds below are the native engine's own (documents are read natively): the native list and this
    //  enumeration correspond one to one, by name, and a test of the contract checks that they do.

    /// <summary>
    /// Stroke dashes (<c>"d"</c>) that could not be read beside the document's model: the stroke is drawn solid. The native
    /// reader draws dashes, so this is reported only for a layer whose shapes it cannot match to the model.
    /// </summary>
    StrokeDashesIgnored = 20,

    /// <summary>
    /// An even-odd fill rule (<c>"r"</c> 2) that could not be applied: the shape is filled non-zero. The native reader
    /// draws even-odd fills, so this is reported only for a layer whose shapes it cannot match to the model.
    /// </summary>
    EvenOddFillApproximated = 21,

    /// <summary>
    /// A gradient fill's or gradient stroke's own opacity (<c>"o"</c>) or opacity stops that could not be applied: drawn
    /// at full opacity. The native reader draws both, so this is reported only for a layer whose shapes it cannot match
    /// to the model.
    /// </summary>
    GradientOpacityIgnored = 22,

    /// <summary>
    /// An animated split position on a shape group's transform that could not be applied: the first keyframe's
    /// position is used. The native reader draws split positions, so this is reported only for a layer whose shapes it
    /// cannot match to the model.
    /// </summary>
    SplitPositionApproximated = 23,

    /// <summary>
    /// A precomposition that holds itself, directly or through other precompositions: it is drawn once on each path
    /// into it and not entered again inside itself (the layer that would enter it again draws nothing).
    /// </summary>
    PrecompositionCycleCut = 24,
}
