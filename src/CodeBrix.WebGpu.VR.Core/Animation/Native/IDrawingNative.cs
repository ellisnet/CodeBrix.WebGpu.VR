using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Lottie;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.SafeAreas;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation.Native;

/// <summary>
/// The native services the 2D contract delegates to (see <see cref="DrawingNative"/>). Each member names the
/// function of the native interface that answers it. Arguments are already
/// checked by the calling contract member; an implementation answers or throws.
/// </summary>
internal interface IDrawingNative
{
    /// <summary>Shapes and outlines one line of text (#110, a one-run layout without wrapping).</summary>
    /// <param name="fonts">The registry the family resolves in.</param>
    /// <param name="text">The text.</param>
    /// <param name="size">The em size, calibrated units.</param>
    /// <param name="familyName">The family, or null for the first registered.</param>
    /// <param name="tracking">Extra space after every character but the last, a fraction of the size.</param>
    /// <param name="kerning">Whether kerning is applied.</param>
    /// <param name="missingCharacters">What is drawn for a missing character.</param>
    /// <param name="shaping">Where the glyphs come from.</param>
    /// <returns>The shaped line.</returns>
    TextOutline ShapeLine(FontRegistry fonts, string text, float size, string familyName, float tracking, bool kerning,
        MissingCharacterMode missingCharacters, TextShapingMode shaping);

    /// <summary>The characters of a text a family lacks (#110).</summary>
    /// <param name="fonts">The registry.</param>
    /// <param name="text">The text.</param>
    /// <param name="familyName">The resolved family name.</param>
    /// <returns>The missing characters in text order.</returns>
    MissingCharacter[] FindMissingCharacters(FontRegistry fonts, string text, string familyName);

    /// <summary>Lays out a block of styled runs (#110).</summary>
    /// <param name="fonts">The registry.</param>
    /// <param name="runs">The runs (checked).</param>
    /// <param name="options">The options (checked, a private copy).</param>
    /// <returns>A result made with every measured member filled.</returns>
    TextLayoutResult LayoutText(FontRegistry fonts, TextRunDescriptor[] runs, TextLayoutOptions options);

    /// <summary>Combines two geometries with a boolean operation (#111, op 3).</summary>
    /// <param name="first">The first geometry.</param>
    /// <param name="second">The second geometry.</param>
    /// <param name="operation">The operation.</param>
    /// <param name="tolerance">The flattening tolerance, calibrated units.</param>
    /// <returns>The result.</returns>
    PathGeometry Combine(PathGeometry first, PathGeometry second, PathBooleanOperation operation, double tolerance);

    /// <summary>Combines several geometries with one boolean operation, in order (#111, op 3).</summary>
    /// <param name="operation">The operation.</param>
    /// <param name="geometries">The geometries.</param>
    /// <param name="tolerance">The flattening tolerance.</param>
    /// <returns>The result.</returns>
    PathGeometry CombineAll(PathBooleanOperation operation, IReadOnlyList<PathGeometry> geometries, double tolerance);

    /// <summary>Removes self-overlaps by the geometry's fill rule (#111, op 8).</summary>
    /// <param name="geometry">The geometry.</param>
    /// <param name="tolerance">The flattening tolerance.</param>
    /// <returns>The simplified geometry.</returns>
    PathGeometry Simplify(PathGeometry geometry, double tolerance);

    /// <summary>The filled outline of a stroke (#111, op 4).</summary>
    /// <param name="geometry">The geometry.</param>
    /// <param name="style">The stroke style.</param>
    /// <param name="tolerance">The flattening tolerance.</param>
    /// <returns>The outline.</returns>
    PathGeometry StrokeOutline(PathGeometry geometry, PathStrokeStyle style, double tolerance);

    /// <summary>The geometry grown (or shrunk) by a distance (#111, op 5).</summary>
    /// <param name="geometry">The geometry.</param>
    /// <param name="distance">The distance, calibrated units (negative shrinks).</param>
    /// <param name="join">The corner join.</param>
    /// <param name="miterLimit">The miter limit.</param>
    /// <param name="tolerance">The flattening tolerance.</param>
    /// <returns>The offset geometry.</returns>
    PathGeometry Inflate(PathGeometry geometry, float distance, PathStrokeJoin join, float miterLimit, double tolerance);

    /// <summary>Parses an SVG document (#113, #114): box, node tree, warnings, animation facts.</summary>
    /// <param name="svg">The document (its markup and fonts).</param>
    /// <returns>What the parse found.</returns>
    SvgDocumentInfo ParseSvg(DrawingSvg svg);

    /// <summary>Renders an SVG document at a scale and encodes it as PNG (#109 on a one-element drawing).</summary>
    /// <param name="svg">The document.</param>
    /// <param name="scale">Pixels per document unit.</param>
    /// <param name="background">The colour behind it.</param>
    /// <returns>The PNG bytes.</returns>
    byte[] RasterizeSvg(DrawingSvg svg, float scale, DrawingColor background);

    /// <summary>Evaluates an SVG document's own animations at a document time (#114).</summary>
    /// <param name="svg">The document.</param>
    /// <param name="time">The document time, seconds.</param>
    /// <returns>The frame.</returns>
    DrawingSvgAnimationFrame EvaluateSvgAnimations(DrawingSvg svg, double time);

    /// <summary>The bounds of an SVG part, calibrated units, as its shape draws it now (#114).</summary>
    /// <param name="shape">The shape.</param>
    /// <param name="partId">The part's id.</param>
    /// <returns>The bounds, or null.</returns>
    RectangleF? GetSvgPartBounds(DrawingSvgShape shape, string partId);

    /// <summary>Renders a session at its time into RGBA pixels and waits (#109, what 0).</summary>
    /// <param name="session">The session (its description is written for the render).</param>
    /// <param name="destination">At least width x height x 4 bytes: straight-alpha RGBA, rows top first.</param>
    /// <param name="size">The output size, pixels.</param>
    /// <param name="includeBackground">Whether the background is drawn.</param>
    /// <param name="safeAreaOverlay">An overlay to draw on top, or null.</param>
    /// <param name="debugOverlay">A debug read-out to draw on top, or null.</param>
    void RenderPixels(DrawingSession session, Span<byte> destination, DrawingSizeI size, bool includeBackground,
        SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay);

    /// <summary>Renders a session's (or one layer's) mask and waits (#109, what 1 or 2).</summary>
    /// <param name="session">The session.</param>
    /// <param name="layer">One layer, or null for all.</param>
    /// <param name="size">The output size, pixels.</param>
    /// <param name="meaning">What a value means.</param>
    /// <returns>Width x height values 0..1, rows top first.</returns>
    float[] RenderMask(DrawingSession session, DrawingLayer layer, Size size, MaskMeaning meaning);

    /// <summary>The hard-edged ownership map of a session or one layer (#121).</summary>
    /// <param name="session">The session.</param>
    /// <param name="layer">One layer, or null for all.</param>
    /// <param name="size">The map's size, pixels.</param>
    /// <returns>The map.</returns>
    DrawingOwnershipMap CreateOwnershipMap(DrawingSession session, DrawingLayer layer, Size size);

    /// <summary>The warnings of a Lottie document's native read (#115, #116).</summary>
    /// <param name="lottie">The document.</param>
    /// <returns>The warnings.</returns>
    DrawingLottieWarning[] ReadLottieWarnings(DrawingLottie lottie);

    /// <summary>A detail map from a picture's edges (#120, the painting planner).</summary>
    /// <param name="picture">The picture.</param>
    /// <param name="options">How edges are found.</param>
    /// <returns>The map.</returns>
    DetailValues DetailFromPictureEdges(ImageSource picture, EdgeDetailOptions options);

    /// <summary>
    /// Releases at once what the native side holds for an object of the contract (its uploaded copy - a picture, a
    /// document, a stroke set, brush tips, a water or colour source - and, for a live picture, every session's copy).
    /// Drawings already made keep their own; a later use uploads it again. Nothing when nothing is held.
    /// </summary>
    /// <param name="owner">The object.</param>
    void Release(object owner);

    /// <summary>Releases at once the native drawing fonts made from a registry's registrations (made again when needed).</summary>
    /// <param name="registry">The registry.</param>
    void ReleaseFonts(FontRegistry registry);
}
