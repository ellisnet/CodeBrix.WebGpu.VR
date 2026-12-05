using System;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Water;

//One time's form of a water source: a ripple field packed for the time, or a height picture with
//  how its red channel becomes height ((red - bias) x scale) - evaluated per pixel by the
//  reference's shader arithmetic (ripple_water / picture_water)
internal sealed class WaterTap
{
    private readonly RippleMath _ripples;
    private readonly byte[] _red;
    private readonly int _width;
    private readonly int _height;
    private readonly float _x0, _y0, _x1, _y1;
    private readonly float _scale;
    private readonly float _bias;

    internal WaterTap(RippleMath ripples)
    {
        _ripples = ripples;
    }

    internal WaterTap(byte[] red, int width, int height, RectangleF place, float scale, float bias)
    {
        _red = red;
        _width = width;
        _height = height;
        _x0 = place.X;
        _y0 = place.Y;
        _x1 = place.Right;
        _y1 = place.Bottom;
        _scale = scale;
        _bias = bias;
    }

    internal RippleMath Ripples => _ripples;

    //Live drops the cap left out (ripples only)
    internal int Skipped => _ripples?.Skipped ?? 0;

    //The water at a point of the water's coordinates
    internal RippleSample Evaluate(float x, float y) => _ripples != null ? _ripples.Evaluate(x, y) : PictureWater(x, y);

    //An upper bound of the water's slope anywhere (height units per water unit): the ripples' bound,
    //  or a picture's full range of heights over one texel
    internal float SlopeBound()
    {
        if (_ripples != null) { return _ripples.SlopeBound(); }
        float texel = MathF.Min(MathF.Abs((_x1 - _x0) / Math.Max(_width, 1)), MathF.Abs((_y1 - _y0) / Math.Max(_height, 1)));
        return texel > 0f ? MathF.Abs(_scale) / texel : 0f;
    }

    //effects.wgsl picture_height: bilinear, clamped to the picture's edge
    private float PictureHeight(float qx, float qy)
    {
        float u = (qx - _x0) / (_x1 - _x0), v = (qy - _y0) / (_y1 - _y0);
        float x = (u * _width) - 0.5f, y = (v * _height) - 0.5f;
        float fx0 = MathF.Floor(x), fy0 = MathF.Floor(y);
        float fx = x - fx0, fy = y - fy0;
        int i = (int)Math.Clamp(fx0, -2f, _width + 1f), j = (int)Math.Clamp(fy0, -2f, _height + 1f);
        float top = (Red(i, j) * (1f - fx)) + (Red(i + 1, j) * fx);
        float bottom = (Red(i, j + 1) * (1f - fx)) + (Red(i + 1, j + 1) * fx);
        return (((top * (1f - fy)) + (bottom * fy)) - _bias) * _scale;
    }

    private float Red(int i, int j) => _red[(Math.Clamp(j, 0, _height - 1) * _width) + Math.Clamp(i, 0, _width - 1)] / 255f;

    //effects.wgsl picture_water: the slope by central differences one texel either side, the
    //  Laplacian from the same taps and the centre
    private RippleSample PictureWater(float qx, float qy)
    {
        float tx = (_x1 - _x0) / _width, ty = (_y1 - _y0) / _height;
        float h0 = PictureHeight(qx, qy);
        float hl = PictureHeight(qx - tx, qy), hr = PictureHeight(qx + tx, qy);
        float hu = PictureHeight(qx, qy - ty), hd = PictureHeight(qx, qy + ty);
        return new RippleSample
        {
            Height = h0,
            SlopeX = (hr - hl) / (2f * tx),
            SlopeY = (hd - hu) / (2f * ty),
            Focus = ((hl + hr - (2f * h0)) / (tx * tx)) + ((hu + hd - (2f * h0)) / (ty * ty)),
        };
    }
}
