using System;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

//The picture measures detail maps and direction fields share - luminance, Sobel gradients - and the
//  bilinear reading of a grid laid over a rectangle. Plain float arithmetic in a fixed order
internal static class PictureMeasures
{
    //A picture's luminance: Rec. 709 weights of the encoded channels, times alpha clamped to 0..1
    //  (so the edge of an opaque shape over transparency counts as an edge)

    //Sobel gradients of a plane (x to the right, y down), the edge pixels repeated beyond the
    //  edges; row by row, left to right

    private static float At(float[] d, int w, int h, int x, int y)
        => d[(Math.Clamp(y, 0, h - 1) * w) + Math.Clamp(x, 0, w - 1)];

    //Bilinear sampling of a row-major grid laid over a rectangle, between cell centres, clamped to
    //  the edge cells
    internal static float Bilinear(float[] data, int width, int height, RectangleF destination, float x, float y)
    {
        Axis(x, destination.X, destination.Width, width, out int i0, out int i1, out float fx);
        Axis(y, destination.Y, destination.Height, height, out int j0, out int j1, out float fy);
        float top = data[(j0 * width) + i0] + ((data[(j0 * width) + i1] - data[(j0 * width) + i0]) * fx);
        float bottom = data[(j1 * width) + i0] + ((data[(j1 * width) + i1] - data[(j1 * width) + i0]) * fx);
        return top + ((bottom - top) * fy);
    }

    //The two cells either side of a coordinate along one axis and the weight of the second,
    //  clamped to the grid (NaN reads the first cell)
    internal static void Axis(float v, float origin, float extent, int count, out int first, out int second, out float weight)
    {
        int last = Math.Max(count - 1, 0);
        float p = (((v - origin) / extent) * count) - 0.5f;
        if (!(p > 0f))
        {
            first = second = 0;
            weight = 0f;
            return;
        }
        if (p >= last)
        {
            first = second = last;
            weight = 0f;
            return;
        }
        float floor = MathF.Floor(p);
        first = (int)floor;
        second = Math.Min(first + 1, last);
        weight = p - first;
    }
}
