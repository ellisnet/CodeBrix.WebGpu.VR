using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Animation.Fills;

/// <summary>
/// The common part of the gradient fills: an ordered list of <see cref="ColorStop"/> values
/// and a <see cref="GradientSpread"/>. Colors are interpolated per channel in straight
/// (not premultiplied) sRGB, alpha included - the same rule
/// <see cref="CodeBrix.WebGpu.VR.Animation.Animation.ColorRamp"/> uses, so a ramp's stops passed
/// to a gradient paint the colors the ramp reports. A fill made with another
/// <see cref="ColorInterpolation"/> (<c>WithInterpolation</c> on each gradient type) mixes each
/// segment between two stops in that space instead, exactly as <see cref="ColorMix"/> does.
/// </summary>
public abstract class GradientFill : ShapeFill
{
    //The number of straight sRGB pieces a segment mixed in another space is drawn as: each piece
    //  is an 8-bit stop computed by ColorMix, and both canvases interpolate straight between them
    internal const int SegmentPieces = 64;

    private readonly ColorStop[] _stops;
    private ColorInterpolation _interpolation = ColorInterpolation.Srgb;

    /// <summary>How the area beyond the first and last stop is painted.</summary>
    public GradientSpread Spread { get; }

    /// <summary>The number of color stops.</summary>
    public int StopCount => _stops.Length;

    /// <summary>
    /// The space each segment between two stops is mixed in; <see cref="ColorInterpolation.Srgb"/>
    /// (the default) paints exactly as gradients always have.
    /// </summary>
    public ColorInterpolation Interpolation => _interpolation;

    //A copy of this fill mixing in another space (the subclasses' WithInterpolation)
    private protected GradientFill CopyWithInterpolation(ColorInterpolation interpolation)
    {
        if (!Enum.IsDefined(interpolation)) { throw new ArgumentOutOfRangeException(nameof(interpolation)); }
        var copy = (GradientFill)MemberwiseClone();
        copy._interpolation = interpolation;
        return copy;
    }

    private protected GradientFill(IReadOnlyList<ColorStop> stops, GradientSpread spread, string stopsParameterName)
    {
        _stops = ColorStop.ValidateAndCopy(stops, stopsParameterName);
        if (spread != GradientSpread.Pad && spread != GradientSpread.Repeat && spread != GradientSpread.Reflect)
        {
            throw new ArgumentOutOfRangeException(nameof(spread));
        }
        Spread = spread;
    }

    /// <summary>
    /// Returns a snapshot copy of the gradient's color stops, in order.
    /// </summary>
    /// <returns>A new array holding the stops.</returns>
    public ColorStop[] GetStops() => (ColorStop[])_stops.Clone();

    internal DrawingColor[] GetBackendColors()
    {
        if (_interpolation != ColorInterpolation.Srgb) { return GetDenseStops(out _); }
        var colors = new DrawingColor[_stops.Length];
        for (int i = 0; i < _stops.Length; i++)
        {
            colors[i] = GraphicsInterop.ToGraphics(_stops[i].Color);
        }
        return colors;
    }

    internal float[] GetPositions()
    {
        if (_interpolation != ColorInterpolation.Srgb)
        {
            GetDenseStops(out float[] dense);
            return dense;
        }
        var positions = new float[_stops.Length];
        for (int i = 0; i < _stops.Length; i++)
        {
            positions[i] = _stops[i].Position;
        }
        return positions;
    }

    //The stops of a fill mixed in another space, densified: every segment of distinct positions
    //  drawn as SegmentPieces straight pieces whose inner stops ColorMix computes (a jump - two
    //  stops at one position - stays a jump)
    internal DrawingColor[] GetDenseStops(out float[] positions)
    {
        var colors = new List<DrawingColor>();
        var at = new List<float>();
        for (int i = 0; i < _stops.Length; i++)
        {
            colors.Add(GraphicsInterop.ToGraphics(_stops[i].Color));
            at.Add(_stops[i].Position);
            if (i + 1 >= _stops.Length) { break; }
            float p0 = _stops[i].Position;
            float p1 = _stops[i + 1].Position;
            if (!(p1 > p0)) { continue; }
            Rgba32 a = _stops[i].Color.ToPixel<Rgba32>();
            Rgba32 b = _stops[i + 1].Color.ToPixel<Rgba32>();
            for (int k = 1; k < SegmentPieces; k++)
            {
                float u = k / (float)SegmentPieces;
                Rgba32 mixed = ColorMix.MixPixel(a, b, u, _interpolation);
                colors.Add(new DrawingColor(mixed.R, mixed.G, mixed.B, mixed.A));
                at.Add(p0 + ((p1 - p0) * u));
            }
        }
        positions = at.ToArray();
        return colors.ToArray();
    }

}
