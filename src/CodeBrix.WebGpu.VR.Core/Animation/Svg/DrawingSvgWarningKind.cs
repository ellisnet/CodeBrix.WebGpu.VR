namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// The reasons a loaded SVG document can render as something other than an exact rendition
/// of what it asked for. Every one of them is a graceful degradation - the document still
/// renders - and every one is reported through <see cref="DrawingSvg.Warnings"/>.
/// </summary>
public enum DrawingSvgWarningKind
{
    /// <summary>
    /// A filter node the renderer does not evaluate passed its input through unchanged (or, for a
    /// shader it cannot use as a filter source, contributed nothing); the message names it. Every
    /// SVG filter primitive is evaluated (the native renderer runs them on the GPU), so this marks a
    /// node outside that set; the native renderer does not report it.
    /// </summary>
    UnsupportedFilterPrimitive,

    /// <summary>
    /// A Perlin-noise shader met somewhere other than an <c>feTurbulence</c> filter primitive
    /// (where the noise is generated) was dropped, so it contributes nothing.
    /// </summary>
    TurbulenceDropped,

    /// <summary>
    /// A text run arrived as glyph identifiers with no characters behind them, so it could
    /// not be shaped through the registered fonts and was skipped.
    /// </summary>
    GlyphIdTextRunUnsupported,

    /// <summary>
    /// A <c>textPath</c> run was recorded but not drawn: laying glyphs along a path is not
    /// implemented.
    /// </summary>
    TextOnPathUnsupported,

    /// <summary>
    /// The document draws text but no fonts were registered before it was loaded, so every
    /// run outlines to nothing. Register the fonts the document needs through
    /// <see cref="DrawingSvg.Fonts"/> BEFORE calling a load method.
    /// </summary>
    NoFontsRegistered,

    /// <summary>
    /// One of the document's own animations (a SMIL element or a CSS animation) is not played:
    /// an event or other non-time begin, an attribute that cannot be animated, a value that
    /// does not parse, a target that is not drawn - the message says which.
    /// </summary>
    AnimationIgnored,

    /// <summary>
    /// One of the document's own animations is played in an approximated way; the message
    /// says how.
    /// </summary>
    AnimationApproximated,

    /// <summary>
    /// CSS in the document's <c>&lt;style&gt;</c> that the animation reader does not use: other
    /// at-rules (<c>@media</c>, <c>@supports</c> ...) or a selector it cannot match.
    /// </summary>
    CssIgnored,

    /// <summary>
    /// The document has a <c>&lt;script&gt;</c> or an event attribute (<c>onclick</c> ...): scripts
    /// never run, so scripted animation is not played.
    /// </summary>
    ScriptIgnored,

    /// <summary>
    /// A filter primitive attribute is not honoured; the primitive is still drawn. This covers
    /// <c>kernelUnitLength</c> on <c>feConvolveMatrix</c>, <c>feDiffuseLighting</c> and
    /// <c>feSpecularLighting</c>: the kernel and the surface normals step one device pixel.
    /// </summary>
    FilterAttributeIgnored,

    /// <summary>
    /// A font registered on <see cref="DrawingSvg.Fonts"/> declares the same family, weight, width
    /// and slope as one registered before it, and replaced it; the message names both sources
    /// (the registry's own <c>Warnings</c> list them too).
    /// </summary>
    FontReplaced,

    // The kinds below are the native engine's own (the documents are read natively): the native list and this
    //  enumeration correspond one to one, by name, and a test of the contract checks that they do.

    /// <summary>
    /// The document's text names a font family that none of the registered fonts has: that text is drawn in the
    /// registry's first family (there is never a system-font fallback). The message names the family.
    /// </summary>
    FontSubstituted,

    /// <summary>
    /// An animation targets an element inside content a <c>&lt;use&gt;</c> instances (or the <c>&lt;use&gt;</c>d
    /// element itself): those ids are cleared when the document is read, so it is not played. Give the
    /// <c>&lt;use&gt;</c> element an id of its own and animate that.
    /// </summary>
    AnimationTargetInsideUse,

    /// <summary>
    /// No longer reported: <c>&lt;pattern&gt;</c> fills and strokes are drawn (the tile rendered into a picture and
    /// repeated). Kept so the list matches the native one member for member.
    /// </summary>
    PatternNotDrawn,

    /// <summary>
    /// No longer reported: luminance masks (the SVG default <c>mask-type</c>) are applied by their content's luminance.
    /// Kept so the list matches the native one member for member.
    /// </summary>
    LuminanceMaskApproximated,

    /// <summary>
    /// The document draws a picture (an embedded <c>data:</c> image or an external <c>href</c>): the native engine
    /// decodes and fetches nothing, so the picture is drawn only when its pixels are supplied.
    /// </summary>
    ImageNeedsPixels,

    /// <summary>
    /// No longer reported: an <c>&lt;image&gt;</c> that is itself an SVG document (a <c>data:</c> URL) is drawn as the
    /// nested document's vector content. Kept so the list matches the native one member for member.
    /// </summary>
    NestedSvgImageNotDrawn,
}
