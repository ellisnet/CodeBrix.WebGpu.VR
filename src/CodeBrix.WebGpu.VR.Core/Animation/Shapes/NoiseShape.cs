using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.Imaging.PixelFormats;
using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Shapes;

/// <summary>
/// A rectangle filled with seeded coherent noise COMPUTED PER OUTPUT PIXEL: grain, clouds,
/// dissolve patterns, textured fills, pool light. The planes' parameters - kind (value, gradient or
/// caustics), seed, frequency (lattice cells per calibrated unit), z, octaves, lacunarity, gain,
/// offset - and the planes' rules (the pixel centre sampled, fractal octaves with the seed advanced
/// per octave, the sum divided by the amplitudes and clamped to -1..1), with the value mapped
/// through a colour ramp (-1 is the ramp's start, 1 its end).
/// <para>
/// THE PATTERN is the reference renderer's on-screen noise: its 32-bit lattice hash in
/// single-precision arithmetic, transcribed from its shader - the SAME CHARACTER as
/// <see cref="DrawingNoise"/> but deliberately NOT the same pattern for a seed (DrawingNoise hashes
/// with 64-bit integers in double precision, and stays exactly as it is). The caustics kind is the
/// same pattern as <see cref="DrawingNoise.Caustics(double, double, double, long)"/>. Use
/// DrawingNoise where a value is READ (positions, jitter) and this shape where noise is SEEN.
/// <see cref="Evaluate(float, float)"/> gives the value at any point of the shape's coordinates;
/// it is the same in both packages.
/// </para>
/// <para>
/// DRAWING: each output pixel of the rectangle's box is computed at its centre, mapped back into
/// the shape's own coordinates (so the noise follows every transform, sharp at any zoom), and the
/// result is composited 1:1 under an anti-aliased clip to the rectangle. Masks, effects and
/// opacity apply as to any shape; the layer's colour and the shape's colour are not used.
/// ANIMATE it by setting <see cref="Z"/> (or <see cref="Seed"/>) - for example from a
/// <c>DrawingAnimations.Bind(Action&lt;double&gt;)</c> callback: <c>noise.Z = time * speed</c>.
/// </para>
/// </summary>
public sealed class NoiseShape : DrawingShape
{
    //The ramp's samples (the reference renderer's ramp texture size)
    private const int RampSamples = 512;

    private readonly NoiseShapeOptions _options;
    private readonly float[] _ramp;
    private readonly Vector4 _rampAverage;
    private long _seed;
    private double? _z;

    /// <summary>
    /// A noise rectangle at <paramref name="area"/> (calibrated units).
    /// </summary>
    /// <param name="area">The rectangle, calibrated units; width and height above 0.</param>
    /// <param name="kind">Value, gradient or caustics noise.</param>
    /// <param name="seed">The seed (folded to the 32 bits the pattern hashes with; the caustics kind takes the low 32 bits).</param>
    /// <param name="frequency">Lattice cells per calibrated unit; a finite number above 0 (0.02 gives features about 50 units across).</param>
    /// <param name="options">The fill options and ramp; or <c>null</c> for the defaults. Copied.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the area is empty or not finite, the kind is unknown, or the frequency is not a finite number above 0.</exception>
    public NoiseShape(RectangleF area, DrawingNoiseKind kind, long seed, float frequency, NoiseShapeOptions options = null)
        : base(Stroke.DefaultWidth, (Color?)null)
    {
        if (!(area.Width > 0f) || !(area.Height > 0f) || !float.IsFinite(area.X) || !float.IsFinite(area.Y)
            || !float.IsFinite(area.Width) || !float.IsFinite(area.Height))
        {
            throw new ArgumentOutOfRangeException(nameof(area));
        }
        if (kind != DrawingNoiseKind.Value && kind != DrawingNoiseKind.Gradient && kind != DrawingNoiseKind.Caustics)
        {
            throw new ArgumentOutOfRangeException(nameof(kind));
        }
        if (!(frequency > 0f) || !float.IsFinite(frequency)) { throw new ArgumentOutOfRangeException(nameof(frequency)); }
        Area = area;
        Kind = kind;
        _seed = seed;
        Frequency = frequency;
        _options = (options ?? new NoiseShapeOptions()).Clone();
        _z = _options.Z;
        ColorRamp ramp = _options.Ramp ?? new ColorRamp(CodeBrix.Imaging.Color.Black, CodeBrix.Imaging.Color.White);
        _ramp = BuildRamp(ramp);
        _rampAverage = LookColors.GradientAverage(ramp.GetStops());
    }

    /// <summary>The rectangle, calibrated units.</summary>
    public RectangleF Area { get; }

    /// <summary>The kind of noise.</summary>
    public DrawingNoiseKind Kind { get; }

    /// <summary>Lattice cells per calibrated unit.</summary>
    public float Frequency { get; }

    /// <summary>The seed. Setting it redraws the shape's layer on the next render.</summary>
    public long Seed
    {
        get => _seed;
        set
        {
            if (_seed == value) { return; }
            _seed = value;
            MarkChanged();
        }
    }

    /// <summary>
    /// The third coordinate for evolving noise, or <c>null</c> for 2D noise (starts as the options'
    /// <see cref="NoiseShapeOptions.Z"/>). Setting it redraws the shape's layer on the next render.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public double? Z
    {
        get => _z;
        set
        {
            if (value.HasValue && !double.IsFinite(value.Value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            if (_z == value) { return; }
            _z = value;
            MarkChanged();
        }
    }

    /// <summary>A copy of the shape's options (its <see cref="NoiseShapeOptions.Z"/> is the shape's current <see cref="Z"/>).</summary>
    /// <returns>The options.</returns>
    public NoiseShapeOptions GetOptions()
    {
        NoiseShapeOptions copy = _options.Clone();
        copy.Z = _z;
        return copy;
    }

    /// <summary>A new shape with the same parameters at another z.</summary>
    /// <param name="z">The third coordinate.</param>
    /// <returns>The new shape.</returns>
    public NoiseShape WithZ(double z)
    {
        NoiseShapeOptions options = GetOptions();
        options.Z = z;
        return new NoiseShape(Area, Kind, _seed, Frequency, options);
    }

    /// <summary>
    /// The noise value, -1..1, at a point of the shape's own coordinates (calibrated units) - what
    /// the pixel whose centre maps there shows before the ramp. Single-precision arithmetic, the
    /// same in both packages.
    /// </summary>
    /// <param name="x">The x coordinate.</param>
    /// <param name="y">The y coordinate.</param>
    /// <returns>The value.</returns>
    public float Evaluate(float x, float y)
        => ShaderNoise.Value(Kind, ShaderNoise.FoldSeed(Kind, _seed), x, y, Frequency, _z.HasValue, _z.HasValue ? (float)_z.Value : 0f,
            _options.Octaves, (float)_options.Lacunarity, (float)_options.Gain, (float)_options.OffsetX, (float)_options.OffsetY);

    //The premultiplied working-space colour of a value (the ramp sampled as the reference
    //  renderer samples its ramp texture: 512 samples, straight interpolation between two)
    internal Vector4 RampAt(float value)
    {
        float t = (value * 0.5f) + 0.5f;
        t = t < 0f ? 0f : (t > 1f ? 1f : t);
        float x = t * (RampSamples - 1);
        float fi = MathF.Floor(x);
        int i = (int)(fi < 0f ? 0f : (fi > RampSamples - 1 ? RampSamples - 1 : fi));
        int j = Math.Min(i + 1, RampSamples - 1);
        float f = x - i;
        f = f < 0f ? 0f : (f > 1f ? 1f : f);
        int a = i * 4, b = j * 4;
        float s = 1f - f;
        return new Vector4((_ramp[a] * s) + (_ramp[b] * f), (_ramp[a + 1] * s) + (_ramp[b + 1] * f),
            (_ramp[a + 2] * s) + (_ramp[b + 2] * f), (_ramp[a + 3] * s) + (_ramp[b + 3] * f));
    }

    //The flat look's colour: the ramp's average
    internal Vector4 RampAverage => _rampAverage;

    private static float[] BuildRamp(ColorRamp ramp)
    {
        var values = new float[RampSamples * 4];
        for (int i = 0; i < RampSamples; i++)
        {
            Rgba32 c = ramp.At(i / (double)(RampSamples - 1)).ToRgba32();
            float alpha = c.A / 255f;
            WorkingColorSpace space = WorkingColorSpaces.Default;
            values[i * 4] = WorkingColorSpaces.ToWorking(c.R / 255f, space) * alpha;
            values[(i * 4) + 1] = WorkingColorSpaces.ToWorking(c.G / 255f, space) * alpha;
            values[(i * 4) + 2] = WorkingColorSpaces.ToWorking(c.B / 255f, space) * alpha;
            values[(i * 4) + 3] = alpha;
        }
        return values;
    }

    /// <summary>The rectangle.</summary>
    /// <returns>The bounds, calibrated units.</returns>
    public override RectangleF? GetBounds() => Area;

    /// <summary>The rectangle as geometry.</summary>
    /// <returns>The outline.</returns>
    public override PathGeometry GetOutline() => PathGeometry.Rectangle(Area);

    /// <summary>The area the noise covers: its whole rectangle (the ramp's own transparency is not looked at).</summary>
    /// <param name="tolerance">Not used.</param>
    /// <returns>One geometry.</returns>
    public override IReadOnlyList<PathGeometry> GetCoverageAreas(float tolerance) => new[] { GetOutline() };

    private void FillPixels(int left, int top, int width, int height, Matrix3x2 toLocal, float[] premultiplied)
    {
        uint seed = ShaderNoise.FoldSeed(Kind, _seed);
        bool three = _z.HasValue;
        float z = three ? (float)_z.Value : 0f;
        int octaves = _options.Octaves;
        float lacunarity = (float)_options.Lacunarity, gain = (float)_options.Gain;
        float offsetX = (float)_options.OffsetX, offsetY = (float)_options.OffsetY;
        PlaneKernels.ForRows(height, width * height, y =>
        {
            float cy = top + y + 0.5f;
            for (int x = 0; x < width; x++)
            {
                Vector2 local = Vector2.Transform(new Vector2(left + x + 0.5f, cy), toLocal);
                float v = ShaderNoise.Value(Kind, seed, local.X, local.Y, Frequency, three, z, octaves, lacunarity, gain, offsetX, offsetY);
                Vector4 c = RampAt(v);
                int o = ((y * width) + x) * 4;
                premultiplied[o] = c.X;
                premultiplied[o + 1] = c.Y;
                premultiplied[o + 2] = c.Z;
                premultiplied[o + 3] = c.W;
            }
        });
    }
}
