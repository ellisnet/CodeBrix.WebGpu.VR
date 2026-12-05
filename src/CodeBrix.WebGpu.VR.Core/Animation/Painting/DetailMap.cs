using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Native;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// Detail maps: where a painting needs small, careful strokes. A detail map is a
/// <see cref="DetailValues"/> of 0..1 (1 = the most detail) laid over a rectangle of calibrated
/// units. Make one from a picture's edges (natively), from a layer's mask
/// (<c>session.ExportMask(layer, size)</c>: a face painted carefully), or from values of your own.
/// <see cref="StrokeLayout.Fill"/> reads one to choose stroke sizes. (The source library's maps are
/// <c>DrawingPlane</c>s, a CPU picture type the VR contract does not carry.)
/// </summary>
public static class DetailMap
{
    /// <summary>
    /// A detail map from a picture's edges (luminance gradients, smoothed and normalised) - computed by the native
    /// painting planner (#120a), from the picture's pixels.
    /// </summary>
    /// <param name="picture">The picture.</param>
    /// <param name="options">How edges are found.</param>
    /// <returns>The map, the picture's size.</returns>
    /// <exception cref="ArgumentNullException">Thrown when an argument is null.</exception>
    public static DetailValues FromPictureEdges(ImageSource picture, EdgeDetailOptions options)
    {
        if (picture == null) { throw new ArgumentNullException(nameof(picture)); }
        if (options == null) { throw new ArgumentNullException(nameof(options)); }
        return DrawingNative.Current.DetailFromPictureEdges(picture, options);
    }

    /// <summary>
    /// A map laid over <paramref name="destination"/>, sampled at a point: bilinear between value centres (the
    /// edge values held up to the rectangle's edge), 0 outside the rectangle (or for an empty rectangle).
    /// </summary>
    /// <param name="detail">The map.</param>
    /// <param name="destination">Where the map lies, calibrated units.</param>
    /// <param name="x">The x coordinate, calibrated units.</param>
    /// <param name="y">The y coordinate, calibrated units.</param>
    /// <returns>The value there.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="detail"/> is null.</exception>
    public static float Sample(DetailValues detail, RectangleF destination, float x, float y)
    {
        if (detail == null) { throw new ArgumentNullException(nameof(detail)); }
        if (!(destination.Width > 0f) || !(destination.Height > 0f)
            || !(x >= destination.X && x <= destination.Right && y >= destination.Y && y <= destination.Bottom))
        {
            return 0f;
        }
        return PictureMeasures.Bilinear(detail.Values, detail.Size.Width, detail.Size.Height, destination, x, y);
    }

    //The edge strength at a percentile (0 exclusive to 1) of the values above 0, nearest rank: the
    //  smallest value at least that share of them is at or below; 0 when no value is above 0
    internal static float EdgePercentile(float[] values, float percentile)
    {
        var edges = new List<float>();
        foreach (float v in values)
        {
            if (v > 0f) { edges.Add(v); }
        }
        if (edges.Count == 0) { return 0f; }
        edges.Sort();
        int rank = Math.Clamp((int)Math.Ceiling(percentile * (double)edges.Count), 1, edges.Count) - 1;
        return edges[rank];
    }
}
