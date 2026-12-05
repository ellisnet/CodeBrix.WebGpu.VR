using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// An OWNERSHIP MAP drawn as an element: each map pixel takes the colour of the element that owns
/// it (<see cref="DrawingOwnershipMap.ApplyColors(Span{byte}, IReadOnlyList{Color})"/>), pixels
/// nobody owns the unowned colour, and - when asked - the seams between owners blended in,
/// softened over a 3 x 3 neighbourhood. The coloured map is drawn stretched over
/// <see cref="Destination"/> with nearest sampling (one map pixel per block).
/// <para>
/// THE SEAMS follow the reference renderer: a map pixel is on a boundary when its owner differs
/// from its left or upper neighbour's (the rule of <c>DrawingOwnershipMap.CreateBoundaryPlane</c>,
/// with positions outside the map read at the nearest edge pixel); the boundary is softened by the
/// 3 x 3 Gaussian of sigma 0.8 (weights 0.2195, 0.5611, 0.2195 per axis), multiplied by
/// <see cref="OwnershipShapeOptions.SeamStrength"/>, clamped to 0..1, and the seam colour mixed in
/// by that amount (premultiplied). The coloured map (<see cref="ToRgba"/>) is shared managed
/// arithmetic - the same bytes in both packages.
/// </para>
/// <para>
/// RE-COLOURING (colour pickup from a moving picture, a palette animating): make the shape once,
/// then each new set of colours with <see cref="WithColors(IReadOnlyList{Color})"/>.
/// </para>
/// </summary>
public sealed class OwnershipShape : DrawingShape
{
    //The 3 x 3 Gaussian of sigma 0.8, per axis
    private static readonly float[] SeamWeights = { 0.2195f, 0.5611f, 0.2195f };

    private readonly Color[] _colors;
    private readonly OwnershipShapeOptions _options;
    private readonly byte[] _rgba;
    private readonly Color _representative;

    /// <summary>
    /// The map coloured by <paramref name="colors"/> (one per element, in the map's element order),
    /// drawn over <paramref name="destination"/>.
    /// </summary>
    /// <param name="map">The ownership map.</param>
    /// <param name="colors">One colour per element, indexed like the map.</param>
    /// <param name="destination">Where the map is drawn, calibrated units; width and height above 0.</param>
    /// <param name="options">The unowned colour and the seams; or <c>null</c> for the defaults (transparent, no seams). Copied.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="map"/> or <paramref name="colors"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when there are fewer colours than elements.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the destination is empty or not finite.</exception>
    public OwnershipShape(DrawingOwnershipMap map, IReadOnlyList<Color> colors, RectangleF destination, OwnershipShapeOptions options = null)
        : base(Stroke.DefaultWidth, (Color?)null)
    {
        Map = map ?? throw new ArgumentNullException(nameof(map));
        if (colors == null) { throw new ArgumentNullException(nameof(colors)); }
        if (colors.Count < map.ElementCount) { throw new ArgumentException("There must be a colour for every element.", nameof(colors)); }
        CheckDestination(destination);
        Destination = destination;
        _colors = new Color[map.ElementCount];
        for (int i = 0; i < _colors.Length; i++) { _colors[i] = colors[i]; }
        _options = (options ?? new OwnershipShapeOptions()).Clone();
        _rgba = Colorize(map, _colors, _options);
        _representative = Representative(map, _colors, _options.Unowned);
    }

    /// <summary>
    /// The map coloured by float colours (as <see cref="DrawingOwnershipMap.GetMeanColors(ReadOnlySpan{byte}, int, int)"/>
    /// gives them), converted with the planes' float-to-byte rule.
    /// </summary>
    /// <param name="map">The ownership map.</param>
    /// <param name="colors">One colour per element (X = R, Y = G, Z = B, W = A, each 0..1).</param>
    /// <param name="destination">Where the map is drawn, calibrated units.</param>
    /// <param name="options">The unowned colour and the seams; or <c>null</c> for the defaults.</param>
    /// <returns>The shape.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="map"/> or <paramref name="colors"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when there are fewer colours than elements.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the destination is empty or not finite.</exception>
    public static OwnershipShape FromFloatColors(DrawingOwnershipMap map, IReadOnlyList<Vector4> colors, RectangleF destination,
        OwnershipShapeOptions options = null)
        => new OwnershipShape(map, ToColors(colors), destination, options);

    /// <summary>The map.</summary>
    public DrawingOwnershipMap Map { get; }

    /// <summary>Where the map is drawn, calibrated units.</summary>
    public RectangleF Destination { get; }

    /// <summary>The map's size in pixels.</summary>
    public Size MapSize => Map.Size;

    /// <summary>A copy of the options.</summary>
    /// <returns>The options.</returns>
    public OwnershipShapeOptions GetOptions() => _options.Clone();

    /// <summary>The element colours, indexed like the map.</summary>
    /// <returns>A copy of the colours.</returns>
    public Color[] GetColors() => (Color[])_colors.Clone();

    /// <summary>The SAME map with other colours (one per element); destination and options are this shape's.</summary>
    /// <param name="colors">One colour per element.</param>
    /// <returns>A new shape.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="colors"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when there are fewer colours than elements.</exception>
    public OwnershipShape WithColors(IReadOnlyList<Color> colors) => new OwnershipShape(Map, colors, Destination, _options);

    /// <summary>The same map with other float colours (converted with the planes' float-to-byte rule).</summary>
    /// <param name="colors">One colour per element (each channel 0..1).</param>
    /// <returns>A new shape.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="colors"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when there are fewer colours than elements.</exception>
    public OwnershipShape WithFloatColors(IReadOnlyList<Vector4> colors) => new OwnershipShape(Map, ToColors(colors), Destination, _options);

    /// <summary>The same shape drawn over another destination.</summary>
    /// <param name="destination">Where the map is drawn, calibrated units.</param>
    /// <returns>A new shape.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the destination is empty or not finite.</exception>
    public OwnershipShape WithDestination(RectangleF destination) => new OwnershipShape(Map, _colors, destination, _options);

    /// <summary>
    /// The coloured map as it is drawn: straight-alpha RGBA bytes of the map's size (rows top to
    /// bottom, stride width x 4). The same bytes in both packages.
    /// </summary>
    /// <returns>A new array.</returns>
    public byte[] ToRgba() => (byte[])_rgba.Clone();

    //The flat look's colour: the owners' colours averaged by the pixels each owns
    internal Color RepresentativeColor => _representative;

    /// <summary>The destination rectangle.</summary>
    /// <returns>The bounds, calibrated units.</returns>
    public override RectangleF? GetBounds() => Destination;

    /// <summary>The destination rectangle as geometry.</summary>
    /// <returns>The outline.</returns>
    public override PathGeometry GetOutline() => PathGeometry.Rectangle(Destination);

    /// <summary>The area the map covers: its whole destination rectangle (its colours' transparency is not looked at).</summary>
    /// <param name="tolerance">Not used.</param>
    /// <returns>One geometry.</returns>
    public override IReadOnlyList<PathGeometry> GetCoverageAreas(float tolerance) => new[] { GetOutline() };

    private static void CheckDestination(RectangleF destination)
    {
        if (!(destination.Width > 0f) || !(destination.Height > 0f) || !float.IsFinite(destination.X) || !float.IsFinite(destination.Y)
            || !float.IsFinite(destination.Width) || !float.IsFinite(destination.Height))
        {
            throw new ArgumentOutOfRangeException(nameof(destination));
        }
    }

    private static Color[] ToColors(IReadOnlyList<Vector4> colors)
    {
        if (colors == null) { throw new ArgumentNullException(nameof(colors)); }
        var result = new Color[colors.Count];
        for (int i = 0; i < result.Length; i++)
        {
            Vector4 c = colors[i];
            result[i] = CodeBrix.Imaging.Color.FromRgba(PlaneKernels.UnitToByte(c.X), PlaneKernels.UnitToByte(c.Y),
                PlaneKernels.UnitToByte(c.Z), PlaneKernels.UnitToByte(c.W));
        }
        return result;
    }

    //The coloured map: owners' colours (the map's own ApplyColors over the unowned colour), then
    //  the soft seams mixed in, premultiplied in the working colour space
    internal static byte[] Colorize(DrawingOwnershipMap map, Color[] colors, OwnershipShapeOptions options,
        WorkingColorSpace space = WorkingColorSpaces.Default)
    {
        int width = map.Width, height = map.Height;
        var rgba = new byte[width * height * 4];
        Rgba32 unowned = options.Unowned.ToRgba32();
        for (int o = 0; o < rgba.Length; o += 4)
        {
            rgba[o] = unowned.R;
            rgba[o + 1] = unowned.G;
            rgba[o + 2] = unowned.B;
            rgba[o + 3] = unowned.A;
        }
        map.ApplyColors(rgba, colors);
        if (!options.SeamColor.HasValue) { return rgba; }

        int[] owners = map.ToArray();
        float strength = options.SeamStrength;
        Vector4 seam = Premultiplied(options.SeamColor.Value.ToRgba32(), space);
        var result = new byte[rgba.Length];
        PlaneKernels.ForRows(height, width * height, y =>
        {
            for (int x = 0; x < width; x++)
            {
                float b = 0f;
                for (int dy = -1; dy <= 1; dy++)
                {
                    for (int dx = -1; dx <= 1; dx++)
                    {
                        b += SeamWeights[dx + 1] * SeamWeights[dy + 1] * BoundaryAt(owners, width, height, x + dx, y + dy);
                    }
                }
                float k = PlaneKernels.Clamp01(b * strength);
                int o = ((y * width) + x) * 4;
                Vector4 c = Premultiplied(new Rgba32(rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]), space);
                float s = 1f - k;
                Vector4 mixed = new Vector4((c.X * s) + (seam.X * k), (c.Y * s) + (seam.Y * k), (c.Z * s) + (seam.Z * k), (c.W * s) + (seam.W * k));
                float a = mixed.W;
                if (!(a > 0f)) { continue; }
                result[o] = PlaneKernels.UnitToByte(WorkingColorSpaces.FromWorking(mixed.X / a, space));
                result[o + 1] = PlaneKernels.UnitToByte(WorkingColorSpaces.FromWorking(mixed.Y / a, space));
                result[o + 2] = PlaneKernels.UnitToByte(WorkingColorSpaces.FromWorking(mixed.Z / a, space));
                result[o + 3] = PlaneKernels.UnitToByte(a);
            }
        });
        return result;
    }

    private static Vector4 Premultiplied(Rgba32 c, WorkingColorSpace space)
    {
        float a = c.A / 255f;
        return new Vector4(WorkingColorSpaces.ToWorking(c.R / 255f, space) * a, WorkingColorSpaces.ToWorking(c.G / 255f, space) * a,
            WorkingColorSpaces.ToWorking(c.B / 255f, space) * a, a);
    }

    //The owner at a position, outside the map read at the nearest edge pixel
    private static int OwnerAt(int[] owners, int width, int height, int x, int y)
    {
        int cx = x < 0 ? 0 : (x >= width ? width - 1 : x);
        int cy = y < 0 ? 0 : (y >= height ? height - 1 : y);
        return owners[(cy * width) + cx];
    }

    //1 where the owner differs from the left or upper neighbour's (the reference renderer's
    //  boundary_at, positions outside the map included), else 0
    private static float BoundaryAt(int[] owners, int width, int height, int x, int y)
    {
        int o = OwnerAt(owners, width, height, x, y);
        int left = x > 0 ? OwnerAt(owners, width, height, x - 1, y) : o;
        int up = y > 0 ? OwnerAt(owners, width, height, x, y - 1) : o;
        return o != left || o != up ? 1f : 0f;
    }

    //The owners' colours averaged by the pixels each owns, pixels nobody owns counting as the
    //  unowned colour (alpha-weighted colour, mean alpha)
    private static Color Representative(DrawingOwnershipMap map, Color[] colors, Color unowned)
    {
        double r = 0.0, g = 0.0, b = 0.0, a = 0.0, n = 0.0;
        for (int i = 0; i <= colors.Length; i++)
        {
            int count = i < colors.Length ? map.GetPixelCount(i) : map.UnownedCount;
            if (count == 0) { continue; }
            Rgba32 c = (i < colors.Length ? colors[i] : unowned).ToRgba32();
            double k = count, alpha = c.A / 255.0;
            r += c.R / 255.0 * alpha * k;
            g += c.G / 255.0 * alpha * k;
            b += c.B / 255.0 * alpha * k;
            a += alpha * k;
            n += k;
        }
        if (n == 0.0 || !(a > 0.0)) { return CodeBrix.Imaging.Color.Transparent; }
        return LookColors.ToColor(new Vector4((float)(r / a), (float)(g / a), (float)(b / a), (float)(a / n)));
    }
}
