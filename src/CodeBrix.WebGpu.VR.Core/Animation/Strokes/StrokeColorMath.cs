using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Animation.Fills;
using CodeBrix.WebGpu.VR.Animation.Painting;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

//The stroke rasteriser's colour pickup: the reference renderer's stroke shader arithmetic
//  (picked_colour, colour_rules, palette_target, source_texel, its single-precision Oklab with the
//  pow-based cube root) transcribed line for line in float arithmetic (WGSL mix = a (1 - t) + b t).
//  Colours are straight LINEAR rgb here; the rasteriser converts the result back to encoded values.
//  Math-library calls: MathF.Pow (the transfer curve and the cube root), MathF.Atan2, MathF.Cos,
//  MathF.Sin, MathF.Sqrt
internal sealed class StrokeColorMath
{
    private const int MaxPigments = 32;

    private readonly StrokePickup _pickup;
    private readonly bool _palette;
    private readonly bool _mixOfTwo;
    private readonly bool _broken;
    private readonly int _taps;
    private readonly float _ownWeight;
    private readonly float _snap;
    private readonly float _hue;
    private readonly float _chroma;
    private readonly float _lightness;
    private readonly uint _rulesSeed;
    private readonly float[] _pigments;
    private readonly int _pigmentCount;
    private readonly float _placeX;
    private readonly float _placeY;
    private readonly float _inverseWidth;
    private readonly float _inverseHeight;

    //The colour part of one draw (the reference renderer's draw block h7..h43)
    internal StrokeColorMath(StrokePickup pickup)
    {
        _pickup = pickup;
        _placeX = pickup.Place.X;
        _placeY = pickup.Place.Y;
        _inverseWidth = 1f / pickup.Place.Width;
        _inverseHeight = 1f / pickup.Place.Height;
        _taps = Math.Clamp(pickup.Taps, 1, 5);
        _ownWeight = Math.Clamp(pickup.OwnWeight, 0f, 1f);
        _pigments = new float[MaxPigments * 3];
        ColorRules rules = pickup.Rules;
        PaintPalette palette = rules?.Palette;
        if (palette != null && (palette.Pigments?.Count ?? 0) > 0)
        {
            _palette = true;
            _mixOfTwo = palette.Mode == PaletteMode.MixOfTwo;
            _snap = Single.IsNaN(palette.Snap) ? 0f : Math.Clamp(palette.Snap, 0f, 1f);
            _pigmentCount = Math.Min(palette.Pigments.Count, MaxPigments);
            for (int i = 0; i < _pigmentCount; i++)
            {
                float[] lab = ColorRules.PigmentOklab(palette.Pigments[i]);
                _pigments[i * 3] = lab[0];
                _pigments[(i * 3) + 1] = lab[1];
                _pigments[(i * 3) + 2] = lab[2];
            }
        }
        BrokenColor broken = rules?.Broken;
        if (broken != null)
        {
            _broken = true;
            _hue = (float)(FiniteOrZero(broken.Hue) * (Math.PI / 180.0));
            _chroma = FiniteOrZero(broken.Chroma);
            _lightness = FiniteOrZero(broken.Lightness);
            _rulesSeed = broken.Seed;
        }
    }

    private static float FiniteOrZero(float v) => Single.IsFinite(v) ? v : 0f;

    //The shader's tap k of n along the stroke (s from -0.5 to 0.5): 1 -> the middle, 3 or 5 ->
    //  evenly from -0.4 to 0.4
    internal static float TapOffset(int taps, int k) => taps > 1 ? -0.4f + (0.8f * k / (taps - 1)) : 0f;

    //strokes.wgsl picked_colour: own (straight linear rgb), the stroke as drawn (centre, direction,
    //  normal, length, bow; all in the set's coordinates) and its blended anchor (m0 = a b c d,
    //  m1 = e f); returns straight linear rgb and the alpha factor
    internal Vector3 Picked(Vector3 own, Vector2 center, Vector2 dir, Vector2 nrm, float len, float bow, Vector4 m0, Vector2 m1,
        uint strokeSeed, float strokeOwnWeight, out float alpha)
    {
        Span<Vector4> texels = stackalloc Vector4[5];
        for (int k = 0; k < _taps; k++)
        {
            TapUv(k, center, dir, nrm, len, bow, m0, m1, out float u, out float v);
            _pickup.Source.Sample(u, v, out float r, out float g, out float b, out float a);
            texels[k] = new Vector4(r, g, b, a);
        }
        return FromTexels(own, texels.Slice(0, _taps), strokeSeed, strokeOwnWeight, out alpha);
    }

    //Where tap k of the stroke lies on the source (uv, 0..1 over the place): the centre line point
    //  m0 (centre + dir len s + nrm bow (4 s^2 - 1)) + m1, through the place
    internal void TapUv(int k, Vector2 center, Vector2 dir, Vector2 nrm, float len, float bow, Vector4 m0, Vector2 m1, out float u, out float v)
    {
        float s = TapOffset(_taps, k);
        float across = bow * ((4f * s * s) - 1f);
        float px = center.X + (dir.X * (len * s)) + (nrm.X * across);
        float py = center.Y + (dir.Y * (len * s)) + (nrm.Y * across);
        float qx = (m0.X * px) + (m0.Z * py) + m1.X;
        float qy = (m0.Y * px) + (m0.W * py) + m1.Y;
        u = (qx - _placeX) * _inverseWidth;
        v = (qy - _placeY) * _inverseHeight;
    }

    //The rest of picked_colour from the sampled texels (straight encoded RGBA): averaged in linear
    //  light weighted by alpha, the rules, the Oklab mix with the own colour by the own weight
    internal Vector3 FromTexels(Vector3 own, ReadOnlySpan<Vector4> texels, uint strokeSeed, float strokeOwnWeight, out float alpha)
    {
        float sr = 0f, sg = 0f, sb = 0f, sa = 0f;
        foreach (Vector4 t in texels)
        {
            SourceTexel(t.X, t.Y, t.Z, t.W, out float lr, out float lg, out float lb, out float la);
            sr += lr;
            sg += lg;
            sb += lb;
            sa += la;
        }
        float n = Math.Max(texels.Length, 1);
        float mr = sr / n, mg = sg / n, mb = sb / n, ma = sa / n;
        Vector3 rgb = own;
        if (ma > 1e-6f) { rgb = new Vector3(mr / ma, mg / ma, mb / ma); }
        if (_palette || _broken) { rgb = ColourRules(rgb, strokeSeed); }
        float w = _ownWeight * strokeOwnWeight;
        if (w > 0f)
        {
            Vector3 a0 = LinearToOklab(rgb), a1 = LinearToOklab(own);
            rgb = Clamp01(OklabToLinear(new Vector3(Mix(a0.X, a1.X, w), Mix(a0.Y, a1.Y, w), Mix(a0.Z, a1.Z, w))));
        }
        alpha = Mix(ma, 1f, w);
        return rgb;
    }

    //strokes.wgsl source_texel for straight encoded texels: clamped, decoded, premultiplied
    internal static void SourceTexel(float r, float g, float b, float a, out float lr, out float lg, out float lb, out float la)
    {
        r = Unit(r);
        g = Unit(g);
        b = Unit(b);
        a = Unit(a);
        lr = ColorMix.SrgbToLinear(r) * a;
        lg = ColorMix.SrgbToLinear(g) * a;
        lb = ColorMix.SrgbToLinear(b) * a;
        la = a;
    }

    //strokes.wgsl colour_rules on a straight linear colour
    internal Vector3 ColourRules(Vector3 c, uint strokeSeed)
    {
        Vector3 lab = LinearToOklab(c);
        if (_palette && _pigmentCount > 0)
        {
            Vector3 target = PaletteTarget(lab);
            lab = new Vector3(Mix(lab.X, target.X, _snap), Mix(lab.Y, target.Y, _snap), Mix(lab.Z, target.Z, _snap));
        }
        if (_broken)
        {
            int seed = unchecked((int)strokeSeed);
            float uHue = ColorRules.HashUnit(ShaderNoise.Hash(_rulesSeed, seed, 0, 0));
            float uChroma = ColorRules.HashUnit(ShaderNoise.Hash(_rulesSeed, seed, 1, 0));
            float uLight = ColorRules.HashUnit(ShaderNoise.Hash(_rulesSeed, seed, 2, 0));
            float chroma = MathF.Sqrt((lab.Y * lab.Y) + (lab.Z * lab.Z)) * MathF.Max(1f + (_chroma * uChroma), 0f);
            float hue = MathF.Atan2(lab.Z, lab.Y) + (_hue * uHue);
            lab = new Vector3(Math.Clamp(lab.X + (_lightness * uLight), 0f, 1f), chroma * MathF.Cos(hue), chroma * MathF.Sin(hue));
        }
        return Clamp01(OklabToLinear(lab));
    }

    //strokes.wgsl palette_target: the nearest pigment, or with MixOfTwo the nearest point on any
    //  segment between two pigments; ties go to the earlier pigment (pair)
    internal Vector3 PaletteTarget(Vector3 lab)
    {
        Vector3 best = Pigment(0);
        float bestD = Dist2(lab, best);
        for (int i = 1; i < _pigmentCount; i++)
        {
            Vector3 p = Pigment(i);
            float d = Dist2(lab, p);
            if (d < bestD)
            {
                best = p;
                bestD = d;
            }
        }
        if (_mixOfTwo)
        {
            for (int i = 0; i < _pigmentCount; i++)
            {
                for (int j = i + 1; j < _pigmentCount; j++)
                {
                    Vector3 a = Pigment(i);
                    Vector3 pj = Pigment(j);
                    float abx = pj.X - a.X, aby = pj.Y - a.Y, abz = pj.Z - a.Z;
                    float len2 = (abx * abx) + (aby * aby) + (abz * abz);
                    Vector3 q = a;
                    if (len2 > 0f)
                    {
                        float t = Math.Clamp((((lab.X - a.X) * abx) + ((lab.Y - a.Y) * aby) + ((lab.Z - a.Z) * abz)) / len2, 0f, 1f);
                        q = new Vector3(a.X + (abx * t), a.Y + (aby * t), a.Z + (abz * t));
                    }
                    float d = Dist2(lab, q);
                    if (d < bestD)
                    {
                        best = q;
                        bestD = d;
                    }
                }
            }
        }
        return best;
    }

    private Vector3 Pigment(int i) => new Vector3(_pigments[i * 3], _pigments[(i * 3) + 1], _pigments[(i * 3) + 2]);

    private static float Dist2(Vector3 a, Vector3 b)
    {
        float dx = a.X - b.X, dy = a.Y - b.Y, dz = a.Z - b.Z;
        return (dx * dx) + (dy * dy) + (dz * dz);
    }

    //WGSL mix
    internal static float Mix(float a, float b, float t) => (a * (1f - t)) + (b * t);

    private static float Unit(float v) => v < 0f ? 0f : (v > 1f ? 1f : (Single.IsNaN(v) ? 0f : v));

    private static Vector3 Clamp01(Vector3 v) => new Vector3(Unit(v.X), Unit(v.Y), Unit(v.Z));

    //The shader's sign-preserving cube root (pow never sees 0)
    private static float Cbrt(float v)
    {
        float sign = v > 0f ? 1f : (v < 0f ? -1f : 0f);
        return sign * MathF.Pow(MathF.Max(MathF.Abs(v), 1e-30f), 1f / 3f);
    }

    //strokes.wgsl linear_to_oklab
    internal static Vector3 LinearToOklab(Vector3 c)
    {
        float l = Cbrt((0.41222146f * c.X) + (0.53633255f * c.Y) + (0.051445995f * c.Z));
        float m = Cbrt((0.2119035f * c.X) + (0.6806995f * c.Y) + (0.10739696f * c.Z));
        float s = Cbrt((0.08830246f * c.X) + (0.28171885f * c.Y) + (0.6299787f * c.Z));
        return new Vector3((0.21045426f * l) + (0.7936178f * m) + (-0.004072047f * s),
            (1.9779985f * l) + (-2.4285922f * m) + (0.4505937f * s),
            (0.025904037f * l) + (0.78277177f * m) + (-0.80867577f * s));
    }

    //strokes.wgsl oklab_to_linear (not clamped)
    internal static Vector3 OklabToLinear(Vector3 lab)
    {
        float l = (1f * lab.X) + (0.39633778f * lab.Y) + (0.21580376f * lab.Z);
        float m = (1f * lab.X) + (-0.105561346f * lab.Y) + (-0.06385417f * lab.Z);
        float s = (1f * lab.X) + (-0.08948418f * lab.Y) + (-1.2914855f * lab.Z);
        l = l * l * l;
        m = m * m * m;
        s = s * s * s;
        return new Vector3((4.0767417f * l) + (-3.3077116f * m) + (0.23096994f * s),
            (-1.268438f * l) + (2.6097574f * m) + (-0.34131938f * s),
            (-0.0041960863f * l) + (-0.7034186f * m) + (1.7076147f * s));
    }
}
