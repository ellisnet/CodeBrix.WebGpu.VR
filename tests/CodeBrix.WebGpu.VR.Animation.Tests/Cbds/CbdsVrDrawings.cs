using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Shapes;
using CodeBrix.WebGpu.VR.Animation.Text;

namespace CodeBrix.WebGpu.VR.Animation.Tests.Cbds;

// The fixture drawings that use what only the VR contract has (a LivePicture) or what only the native library makes
// in the VR contract (an ownership map, made here through the internal constructor the native link uses): no CPU
// reference renders these; the native proofs check them by their pixels.
internal static class CbdsVrDrawings
{
    /// <summary>The drawings, by fixture name.</summary>
    public static readonly string[] Names = { "live-ownership" };

    /// <summary>Builds a drawing by name.</summary>
    /// <param name="name">The fixture name.</param>
    /// <param name="fonts">The fonts.</param>
    /// <returns>The session.</returns>
    public static DrawingSession Build(string name, FontRegistry fonts) => name switch
    {
        "live-ownership" => LiveOwnership(fonts),
        _ => throw new ArgumentException("No drawing named " + name, nameof(name)),
    };

    // A live picture (written once here: the native proof writes it again between renders) and an ownership map of
    // three owners and the unowned, coloured, with seams.
    private static DrawingSession LiveOwnership(FontRegistry fonts)
    {
        var session = new DrawingSession(new DrawingSessionOptions { CalibrationSize = new Size(1280, 720), Fonts = fonts, BackgroundFillColor = Color.FromRgb(40, 40, 40) });
        DrawingLayer layer = session.AddLayer("pictures", Color.FromRgb(255, 255, 255));
        session.ActiveLayer = layer;
        var live = new LivePicture(64, 32);
        var rgba = new byte[64 * 32 * 4];
        for (int i = 0; i < 64 * 32; i++)
        {
            rgba[i * 4] = (byte)(i % 64 * 4);
            rgba[(i * 4) + 1] = 80;
            rgba[(i * 4) + 2] = (byte)(i / 64 * 8);
            rgba[(i * 4) + 3] = 255;
        }
        live.Write(rgba);
        session.DrawImage(live.ImageSource, new RectangleF(60, 60, 512, 256), ImageSampling.Nearest);

        DrawingShape a = session.DrawRectangle(0, 0, 10, 10, 1, Color.White, filled: true);
        DrawingShape b = session.DrawRectangle(0, 0, 10, 10, 1, Color.White, filled: true);
        DrawingShape c = session.DrawRectangle(0, 0, 10, 10, 1, Color.White, filled: true);
        a.IsSafeAreaChecked = b.IsSafeAreaChecked = c.IsSafeAreaChecked = false;
        const int W = 32, H = 16;
        var owners = new int[W * H];
        for (int y = 0; y < H; y++)
        {
            for (int x = 0; x < W; x++) { owners[(y * W) + x] = x < 10 ? 0 : x < 20 ? (y < 8 ? 1 : 2) : x < 28 ? 2 : DrawingOwnershipMap.Nobody; }
        }
        var map = new DrawingOwnershipMap(W, H, owners, new DrawingElement[] { a, b, c }, new[] { layer, layer, layer }, new HardEdgeMatrix[3]);
        session.DrawShape(new OwnershipShape(map, new[] { Color.FromRgb(230, 60, 60), Color.FromRgb(60, 200, 90), Color.FromRgb(70, 110, 240) },
            new RectangleF(640, 60, 576, 288), new OwnershipShapeOptions { Unowned = Color.FromRgba(255, 255, 255, 60), SeamColor = Color.Black, SeamStrength = 0.8f }));
        a.StartTime = b.StartTime = c.StartTime = 1000;

        // A text block's pieces: one character each (cluster ranges, as CreatePieces makes them - which needs the
        // native layout to find the pieces, so they are made here by the same constructor), staggered in.
        TextLayoutResult word = session.LayoutText("PIECES", 90);
        System.Reflection.ConstructorInfo piece = typeof(TextBlockShape).GetConstructor(System.Reflection.BindingFlags.NonPublic | System.Reflection.BindingFlags.Instance, null,
            new[] { typeof(TextLayoutResult), typeof(float), typeof(float), typeof(CodeBrix.WebGpu.VR.Animation.Paths.PathStrokeStyle), typeof(Color?), typeof(DrawingColor?),
                typeof(CodeBrix.WebGpu.VR.Animation.Fills.ShapeFill), typeof(bool), typeof(int), typeof(int) }, null);
        for (int k = 0; k < 6; k++)
        {
            var shape = (TextBlockShape)piece.Invoke(new object[] { word, 60f, 420f, null, (Color?)Color.FromRgb(120, 255, 160), null, null, true, k, 1 });
            session.DrawShape(shape);
            var drop = new PointTrack();
            drop.Add(0.2 + (k * 0.2), new PointF(0, -120)).Add(0.8 + (k * 0.2), new PointF(0, 0), EasingKind.CubicOut);
            session.Animations.Bind(shape, AnimatedProperty.Position, drop);
        }
        return session;
    }
}
