using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// Internal, single-source conversions between the CodeBrix.Imaging value types
/// (<see cref="Color"/>, <see cref="Size"/>, <see cref="SizeF"/>, <see cref="Point"/>,
/// <see cref="PointF"/>, <see cref="RectangleF"/>) and the equivalent value types of the
/// graphics backend that this package renders through. The public bridge extension methods
/// (<c>ColorBridgeExtensions</c>, <c>GeometryBridgeExtensions</c>) delegate here so there is
/// exactly one implementation of each mapping, and the library's lower layers (models,
/// shapes, rendering) use it directly to avoid depending on the extensions namespace.
/// </summary>
internal static class GraphicsInterop
{
    internal static DrawingColor ToGraphics(Color color)
    {
        Rgba32 rgba = color.ToPixel<Rgba32>();
        return new DrawingColor(rgba.R, rgba.G, rgba.B, rgba.A);
    }

    internal static DrawingColor? ToGraphics(Color? color) => color.HasValue ? ToGraphics(color.Value) : (DrawingColor?)null;

    internal static Color ToImaging(DrawingColor color) => Color.FromRgba(color.Red, color.Green, color.Blue, color.Alpha);

    internal static Color? ToImaging(DrawingColor? color) => color.HasValue ? ToImaging(color.Value) : (Color?)null;

    internal static DrawingSizeI ToGraphics(Size size) => new DrawingSizeI(size.Width, size.Height);

    internal static Size ToImaging(DrawingSizeI size) => new Size(size.Width, size.Height);

    internal static DrawingSize ToGraphics(SizeF size) => new DrawingSize(size.Width, size.Height);

    internal static SizeF ToImaging(DrawingSize size) => new SizeF(size.Width, size.Height);

    internal static DrawingPointI ToGraphics(Point point) => new DrawingPointI(point.X, point.Y);

    internal static Point ToImaging(DrawingPointI point) => new Point(point.X, point.Y);

    internal static DrawingPoint ToGraphics(PointF point) => new DrawingPoint(point.X, point.Y);

    internal static PointF ToImaging(DrawingPoint point) => new PointF(point.X, point.Y);

    //The backend rectangle stores Left/Top/Right/Bottom; RectangleF stores X/Y/Width/Height -
    //  so the mapping is NOT a field-for-field copy
    internal static DrawingRect ToGraphics(RectangleF rect) => DrawingRect.Create(rect.X, rect.Y, rect.Width, rect.Height);

    internal static RectangleF ToImaging(DrawingRect rect) => new RectangleF(rect.Left, rect.Top, rect.Width, rect.Height);
}
