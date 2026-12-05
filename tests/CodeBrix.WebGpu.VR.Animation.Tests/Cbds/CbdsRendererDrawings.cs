using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Svg;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Cbds;

// The fixture drawings of the 2D renderer's features (picture edges, SVG masks, nested SVG pictures, patterns, filters,
// separate SVG documents named by <image>):
// the same drawings the native proofs render from their fixtures and the CPU reference renders with the source
// library. THIS FILE IS WRITTEN AGAINST THE SHAPE OF THE SOURCE LIBRARY'S API ONLY (as CbdsDrawings): the CPU
// reference compiles a copy of it with nothing changed but the namespaces. The SVG documents are this repository's
// own test documents (tests/assets/svg-renderer; the filter documents of filters/ other than primitives.svg are the
// test documents of CodeBrix.Imaging.Drawing's SVG renderer).
internal static class CbdsRendererDrawings
{
    /// <summary>The drawings, by fixture name.</summary>
    public static readonly string[] Names =
    {
        "picture-edges", "svg-masks-images", "svg-patterns", "svg-filter-primitives", "svg-filter-blur", "svg-filter-lighting", "svg-filter-morphology", "svg-filter-convolve", "svg-filter-displacement", "svg-filter-tile", "svg-filter-turbulence", "svg-filter-combo-paper", "svg-filter-combo-wobble", "svg-external-documents",
    };

    /// <summary>
    /// The repository's tests/assets folder: found from this file's place by default; a copy of this file compiled
    /// elsewhere sets it.
    /// </summary>
    public static string AssetsFolder { get; set; } = DefaultAssetsFolder();

    /// <summary>Builds a drawing by name.</summary>
    /// <param name="name">The fixture name.</param>
    /// <param name="fonts">The fonts (Roboto registered first).</param>
    /// <returns>The session.</returns>
    public static DrawingSession Build(string name, FontRegistry fonts) => name switch
    {
        "picture-edges" => PictureEdges(fonts),
        "svg-masks-images" => SvgDocument(fonts, "masks-nested-images.svg"),
        "svg-patterns" => SvgDocument(fonts, "patterns.svg"),
        "svg-filter-primitives" => SvgDocument(fonts, "filters/primitives.svg"),
        "svg-filter-blur" => SvgDocument(fonts, "filters/filters-blur.svg"),
        "svg-filter-lighting" => SvgDocument(fonts, "filters/lighting.svg"),
        "svg-filter-morphology" => SvgDocument(fonts, "filters/morphology.svg"),
        "svg-filter-convolve" => SvgDocument(fonts, "filters/convolve.svg"),
        "svg-filter-displacement" => SvgDocument(fonts, "filters/displacement.svg"),
        "svg-filter-tile" => SvgDocument(fonts, "filters/tile.svg"),
        "svg-filter-turbulence" => SvgDocument(fonts, "filters/turbulence.svg"),
        "svg-filter-combo-paper" => SvgDocument(fonts, "filters/combo-paper.svg"),
        "svg-filter-combo-wobble" => SvgDocument(fonts, "filters/combo-wobble.svg"),
        "svg-external-documents" => SvgDocumentFile(fonts, "external-documents/page.svg"),
        _ => throw new ArgumentException("No drawing named " + name, nameof(name)),
    };

    /// <summary>The times each drawing is rendered at for the proofs, seconds.</summary>
    /// <param name="name">The fixture name.</param>
    /// <returns>The times.</returns>
    public static double[] ProofTimes(string name) => new[] { 0.0 };

    // A picture with STRAIGHT alpha whose transparent texels carry a colour (a 4-texel border of transparent pure red
    //  around an opaque white square, as picture editors save it), drawn smoothly sampled, scaled up and turned, as an
    //  image and as a sprite, over black: the edges must fade through grey (no red fringe).
    private static DrawingSession PictureEdges(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(0, 0, 0), LayerOpacity = 255 });
        var rgba = new byte[16 * 16 * 4];
        for (int y = 0; y < 16; y++)
        {
            for (int x = 0; x < 16; x++)
            {
                bool inside = x >= 4 && x < 12 && y >= 4 && y < 12;
                int o = ((y * 16) + x) * 4;
                rgba[o] = 255;
                rgba[o + 1] = inside ? (byte)255 : (byte)0;
                rgba[o + 2] = inside ? (byte)255 : (byte)0;
                rgba[o + 3] = inside ? (byte)255 : (byte)0;
            }
        }
        ImageSource picture = ImageSource.FromRgba(rgba, 16, 16);
        DrawingLayer layer = session.AddLayer("pictures", Color.White);
        session.ActiveLayer = layer;
        ImageShape image = session.DrawImage(picture, new RectangleF(120, 120, 480, 480), ImageSampling.Linear);
        image.Transform = new DrawingTransform(new PointF(0, 0), 27f, 1f, 1f, new PointF(360, 360));
        SpriteShape sprite = session.DrawSprite(SpriteSheet.FromGrid(picture, 1, 1), new RectangleF(780, 200, 320, 320));
        sprite.Transform = new DrawingTransform(new PointF(0, 0), -38f, 1f, 1f, new PointF(940, 360));
        session.DrawText("straight alpha, smooth, scaled and turned", 40, 690, 28, Color.White);
        return session;
    }

    // One of the renderer's SVG test documents (tests/assets/svg-renderer), fitted into the whole 1280 x 720 drawing.
    private static DrawingSession SvgDocument(FontRegistry fonts, string file)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(0, 0, 0), LayerOpacity = 255 });
        DrawingLayer layer = session.AddLayer("svg", Color.White);
        session.ActiveLayer = layer;
        var svg = new DrawingSvg();
        if (!svg.FromSvg(System.IO.File.ReadAllText(System.IO.Path.Combine(AssetsFolder, "svg-renderer", file))))
        {
            throw new InvalidOperationException("The test document " + file + " did not load.");
        }
        session.DrawSvg(svg, new RectangleF(0, 0, 1280, 720));
        return session;
    }

    // One of the renderer's SVG test documents LOADED FROM ITS FILE, so that the separate documents its <image> elements
    //  name are read beside it (the source library's rule), fitted into the whole 1280 x 720 drawing.
    private static DrawingSession SvgDocumentFile(FontRegistry fonts, string file)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(0, 0, 0), LayerOpacity = 255 });
        DrawingLayer layer = session.AddLayer("svg", Color.White);
        session.ActiveLayer = layer;
        var svg = new DrawingSvg();
        if (!svg.Load(System.IO.Path.Combine(AssetsFolder, "svg-renderer", file)))
        {
            throw new InvalidOperationException("The test document " + file + " did not load.");
        }
        session.DrawSvg(svg, new RectangleF(0, 0, 1280, 720));
        return session;
    }

    private static string DefaultAssetsFolder([System.Runtime.CompilerServices.CallerFilePath] string thisFile = null)
        => System.IO.Path.GetFullPath(System.IO.Path.Combine(System.IO.Path.GetDirectoryName(thisFile) ?? ".", "..", "..", "assets"));
}
