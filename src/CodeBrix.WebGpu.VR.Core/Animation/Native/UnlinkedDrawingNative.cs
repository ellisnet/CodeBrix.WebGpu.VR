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
/// The native services when the native link is not installed (before CodeBrix.WebGpu.VR.Core's module initializer
/// installs it): every member throws a <see cref="NotSupportedException"/> naming the service and the function of
/// the native interface that answers it; the release members do nothing (nothing is held natively then). Describing a
/// drawing never needs these.
/// </summary>
internal sealed class UnlinkedDrawingNative : IDrawingNative
{
    /// <inheritdoc />
    public TextOutline ShapeLine(FontRegistry fonts, string text, float size, string familyName, float tracking, bool kerning, MissingCharacterMode missingCharacters, TextShapingMode shaping)
        => throw Unlinked("Shapes and outlines one line of text", "cbhmd_drawing_text");

    /// <inheritdoc />
    public MissingCharacter[] FindMissingCharacters(FontRegistry fonts, string text, string familyName)
        => throw Unlinked("The characters of a text a family lacks", "cbhmd_drawing_text");

    /// <inheritdoc />
    public TextLayoutResult LayoutText(FontRegistry fonts, TextRunDescriptor[] runs, TextLayoutOptions options)
        => throw Unlinked("Lays out a block of styled runs", "cbhmd_drawing_text");

    /// <inheritdoc />
    public PathGeometry Combine(PathGeometry first, PathGeometry second, PathBooleanOperation operation, double tolerance)
        => throw Unlinked("Combines two geometries with a boolean operation", "cbhmd_geometry");

    /// <inheritdoc />
    public PathGeometry CombineAll(PathBooleanOperation operation, IReadOnlyList<PathGeometry> geometries, double tolerance)
        => throw Unlinked("Combines several geometries with one boolean operation, in order", "cbhmd_geometry");

    /// <inheritdoc />
    public PathGeometry Simplify(PathGeometry geometry, double tolerance)
        => throw Unlinked("Removes self-overlaps by the geometry's fill rule", "cbhmd_geometry");

    /// <inheritdoc />
    public PathGeometry StrokeOutline(PathGeometry geometry, PathStrokeStyle style, double tolerance)
        => throw Unlinked("The filled outline of a stroke", "cbhmd_geometry");

    /// <inheritdoc />
    public PathGeometry Inflate(PathGeometry geometry, float distance, PathStrokeJoin join, float miterLimit, double tolerance)
        => throw Unlinked("The geometry grown (or shrunk) by a distance", "cbhmd_geometry");

    /// <inheritdoc />
    public SvgDocumentInfo ParseSvg(DrawingSvg svg)
        => throw Unlinked("Parses an SVG document: box, node tree, warnings, animation facts", "cbhmd_svg_info");

    /// <inheritdoc />
    public byte[] RasterizeSvg(DrawingSvg svg, float scale, DrawingColor background)
        => throw Unlinked("Renders an SVG document at a scale and encodes it as PNG", "cbhmd_drawing_render");

    /// <inheritdoc />
    public DrawingSvgAnimationFrame EvaluateSvgAnimations(DrawingSvg svg, double time)
        => throw Unlinked("Evaluates an SVG document's own animations at a document time", "cbhmd_svg_info");

    /// <inheritdoc />
    public RectangleF? GetSvgPartBounds(DrawingSvgShape shape, string partId)
        => throw Unlinked("The bounds of an SVG part, calibrated units, as its shape draws it now", "cbhmd_svg_info");

    /// <inheritdoc />
    public void RenderPixels(DrawingSession session, Span<byte> destination, DrawingSizeI size, bool includeBackground, SafeAreaOverlay safeAreaOverlay, DebugOverlay debugOverlay)
        => throw Unlinked("Renders a session at its time into RGBA pixels and waits", "cbhmd_drawing_render");

    /// <inheritdoc />
    public float[] RenderMask(DrawingSession session, DrawingLayer layer, Size size, MaskMeaning meaning)
        => throw Unlinked("Renders a session's (or one layer's) mask and waits", "cbhmd_drawing_render");

    /// <inheritdoc />
    public DrawingOwnershipMap CreateOwnershipMap(DrawingSession session, DrawingLayer layer, Size size)
        => throw Unlinked("The hard-edged ownership map of a session or one layer", "cbhmd_drawing_ownership_map");

    /// <inheritdoc />
    public DrawingLottieWarning[] ReadLottieWarnings(DrawingLottie lottie)
        => throw Unlinked("The warnings of a Lottie document's native read", "cbhmd_lottie_warnings");

    /// <inheritdoc />
    public DetailValues DetailFromPictureEdges(ImageSource picture, EdgeDetailOptions options)
        => throw Unlinked("A detail map from a picture's edges", "cbhmd_detail_from_edges");

    /// <inheritdoc />
    public void Release(object owner)
    {
        //Nothing is ever held natively without the link
    }

    /// <inheritdoc />
    public void ReleaseFonts(FontRegistry registry)
    {
        //Nothing is ever held natively without the link
    }

    private static NotSupportedException Unlinked(string what, string function)
        => new NotSupportedException("This needs the native library's 2D services (" + function + ": " + what
            + "), which are not installed (CodeBrix.WebGpu.VR.Core installs them when it loads). Describing a drawing "
            + "(shapes, tracks, bindings, timelines, resources) works without them; measuring, laying out, combining, "
            + "parsing documents and rendering need them.");
}
