using System;

namespace CodeBrix.WebGpu.VR.Animation.Water;

//THE RIPPLE MATHS: a field packed for one time (its live drops and swell waves as records of four
//  floats) and the evaluation of ONE POINT from them in single precision - the reference crate's
//  ripple_math.rs `evaluate`, which its shader transcribes step for step; RippleField's height,
//  slope and focus queries and the per-pixel water both go through it.
//  A DROP is two records: [centre x, centre y, front, amplitude], [wavelength, ring width, age, 0]
//  (front and amplitude worked out in double for the time); a SWELL WAVE one: [k dx, k dy, height,
//  phase now]. One drop at distance r (u = r - front, lambda the wavelength, w the ring width,
//  k = 2 pi / lambda): h = amplitude S(r) E(u) sin(k u), S(r) = 1 / sqrt(1 + r / lambda),
//  E(u) = exp(-(u / c)^2) with c = w behind the front and lambda / 4 ahead; nothing beyond one
//  wavelength ahead or three ring widths behind. The slope is dh/dr (x - cx, y - cy) / r; the focus
//  the Laplacian d2h/dr2 + (1 / r) dh/dr with r held at least lambda / 4 in the 1 / r term. With walls
//  each drop also sounds from its 8 mirror images across the place's edges.
internal sealed class RippleMath
{
    //Records (floats) per drop
    internal const int DropFloats = 8;

    //Records (floats) per swell wave
    internal const int WaveFloats = 4;

    internal const float BehindReach = 3f;

    internal const float AheadReach = 1f;

    internal RippleMath(float left, float top, float right, float bottom, float[] records, int drops, int waves, bool walls, int skipped)
    {
        Left = left;
        Top = top;
        Right = right;
        Bottom = bottom;
        Records = records;
        Drops = drops;
        Waves = waves;
        Walls = walls;
        Skipped = skipped;
    }

    internal float Left { get; }

    internal float Top { get; }

    internal float Right { get; }

    internal float Bottom { get; }

    //Drop records then swell records
    internal float[] Records { get; }

    internal int Drops { get; }

    internal int Waves { get; }

    internal bool Walls { get; }

    //Live drops the cap left out (the weakest at the time)
    internal int Skipped { get; }

    //One point, exactly as the reference's shader evaluates a pixel
    internal RippleSample Evaluate(float x, float y)
    {
        var sample = new RippleSample();
        float[] r = Records;
        for (int i = 0; i < Drops; i++)
        {
            int o = i * DropFloats;
            float ax = r[o], ay = r[o + 1];
            if (Walls)
            {
                float x0 = (2f * Left) - ax, x2 = (2f * Right) - ax;
                float y0 = (2f * Top) - ay, y2 = (2f * Bottom) - ay;
                AddRing(ref sample, x, y, x0, y0, r, o);
                AddRing(ref sample, x, y, ax, y0, r, o);
                AddRing(ref sample, x, y, x2, y0, r, o);
                AddRing(ref sample, x, y, x0, ay, r, o);
                AddRing(ref sample, x, y, ax, ay, r, o);
                AddRing(ref sample, x, y, x2, ay, r, o);
                AddRing(ref sample, x, y, x0, y2, r, o);
                AddRing(ref sample, x, y, ax, y2, r, o);
                AddRing(ref sample, x, y, x2, y2, r, o);
            }
            else
            {
                AddRing(ref sample, x, y, ax, ay, r, o);
            }
        }
        int baseIndex = Drops * DropFloats;
        for (int j = 0; j < Waves; j++)
        {
            int o = baseIndex + (j * WaveFloats);
            float kx = r[o], ky = r[o + 1], height = r[o + 2], phaseNow = r[o + 3];
            float phase = (kx * x) + (ky * y) + phaseNow;
            float sn = MathF.Sin(phase), cs = MathF.Cos(phase);
            float h = height * sn;
            sample.Height += h;
            sample.SlopeX += height * cs * kx;
            sample.SlopeY += height * cs * ky;
            sample.Focus -= ((kx * kx) + (ky * ky)) * h;
        }
        return sample;
    }

    //One source of rings (a drop or one of its mirror images) added to a sample
    private static void AddRing(ref RippleSample sample, float x, float y, float cx, float cy, float[] r, int o)
    {
        float front = r[o + 2], amplitude = r[o + 3], lambda = r[o + 4], width = r[o + 5];
        float dx = x - cx;
        float dy = y - cy;
        float distance = MathF.Sqrt((dx * dx) + (dy * dy));
        float u = distance - front;
        if (u > AheadReach * lambda || u < -BehindReach * width) { return; }
        float k = 6.2831855f / lambda;
        float c = u < 0f ? width : 0.25f * lambda;
        float q = u / c;
        float e = MathF.Exp(-(q * q));
        float e1 = -2f * q / c * e;
        float e2 = ((4f * q * q) - 2f) / (c * c) * e;
        float g = 1f + (distance / lambda);
        float s = 1f / MathF.Sqrt(g);
        float s1 = -0.5f / lambda * s / g;
        float s2 = 0.75f / (lambda * lambda) * s / (g * g);
        float sn = MathF.Sin(k * u), cs = MathF.Cos(k * u);
        float p1 = k * cs;
        float p2 = -k * k * sn;
        float h = amplitude * s * e * sn;
        float h1 = amplitude * ((s1 * e * sn) + (s * e1 * sn) + (s * e * p1));
        float h2 = amplitude * ((s2 * e * sn) + (s * e2 * sn) + (s * e * p2) + (2f * ((s1 * e1 * sn) + (s1 * e * p1) + (s * e1 * p1))));
        sample.Height += h;
        if (distance > 0f)
        {
            sample.SlopeX += h1 * dx / distance;
            sample.SlopeY += h1 * dy / distance;
        }
        sample.Focus += h2 + (h1 / MathF.Max(distance, 0.25f * lambda));
    }

    //An upper bound of the water's slope anywhere (height units per water unit): twice the steepest
    //  single ring (two rings meeting) plus every swell wave's steepest slope
    internal float SlopeBound()
    {
        float ring = 0f;
        for (int i = 0; i < Drops; i++)
        {
            int o = i * DropFloats;
            float amplitude = MathF.Abs(Records[o + 3]), lambda = Records[o + 4], width = Records[o + 5];
            float k = 6.2831855f / lambda;
            ring = MathF.Max(ring, amplitude * ((0.5f / lambda) + (0.86f / MathF.Min(width, 0.25f * lambda)) + k));
        }
        float swell = 0f;
        int baseIndex = Drops * DropFloats;
        for (int j = 0; j < Waves; j++)
        {
            int o = baseIndex + (j * WaveFloats);
            float kx = Records[o], ky = Records[o + 1];
            swell += MathF.Abs(Records[o + 2]) * MathF.Sqrt((kx * kx) + (ky * ky));
        }
        return (2f * ring) + swell;
    }
}
