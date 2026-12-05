using System;
using CodeBrix.WebGpu.VR.Animation.Models;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Effects;

/// <summary>
/// The pixel planes' whole-frame operations as a LAYER property (<see cref="DrawingLayer.FrameOperations"/>):
/// a tone curve, a gamma, a vignette and a bloom over everything the layer draws, with the planes'
/// formulas and parameters. The colour operations apply to the STRAIGHT sRGB-encoded colour (the
/// values a plane image holds) of every pixel with some alpha, alpha left alone, in the order tone
/// curve, gamma, vignette; the bloom is added after them. Sizes are in the session's calibrated
/// units (fixed to the frame: the camera does not move or scale them). They are applied where the
/// layer's mask and effects are (the layer's bitmap is post-processed as a whole); with the layer's
/// effects, the blur comes first and the glow and shadow are composited under the result.
/// Immutable: the With methods return copies. An empty set (<see cref="None"/>) changes nothing.
/// </summary>
public sealed class DrawingFrameOperations
{
    /// <summary>No operation.</summary>
    public static readonly DrawingFrameOperations None = new DrawingFrameOperations(null, null, null, null);

    private DrawingFrameOperations(FrameToneCurve? toneCurve, float? gamma, FrameVignette? vignette, FrameBloom? bloom)
    {
        ToneCurve = toneCurve;
        Gamma = gamma;
        Vignette = vignette;
        Bloom = bloom;
    }

    /// <summary>The tone curve <c>v / (1 + k v) * gain</c> (the planes' <c>ApplyToneCurve(k, gain)</c>), or <c>null</c>.</summary>
    public FrameToneCurve? ToneCurve { get; }

    /// <summary><c>pow(v, exponent)</c> for v above 0 (the planes' <c>ApplyGamma</c>), or <c>null</c>.</summary>
    public float? Gamma { get; }

    /// <summary>A vignette, or <c>null</c>.</summary>
    public FrameVignette? Vignette { get; }

    /// <summary>A bloom (blurred light added), or <c>null</c>.</summary>
    public FrameBloom? Bloom { get; }

    /// <summary>True when nothing would change the layer.</summary>
    public bool IsEmpty => !ToneCurve.HasValue && !Gamma.HasValue && !Vignette.HasValue && !Bloom.HasValue;

    /// <summary>A copy with the tone curve <c>v / (1 + k v) * gain</c>.</summary>
    /// <param name="k">The shoulder strength (e.g. 0.15).</param>
    /// <param name="gain">The final multiplier (e.g. 1.08).</param>
    /// <returns>The copy.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a value is not finite.</exception>
    public DrawingFrameOperations WithToneCurve(float k, float gain)
        => new DrawingFrameOperations(new FrameToneCurve(k, gain), Gamma, Vignette, Bloom);

    /// <summary>A copy with a gamma: positive values raised to <paramref name="exponent"/>.</summary>
    /// <param name="exponent">The power; a finite number above 0.</param>
    /// <returns>The copy.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="exponent"/> is not a finite number above 0.</exception>
    public DrawingFrameOperations WithGamma(float exponent)
    {
        if (!(exponent > 0f) || !float.IsFinite(exponent)) { throw new ArgumentOutOfRangeException(nameof(exponent)); }
        return new DrawingFrameOperations(ToneCurve, exponent, Vignette, Bloom);
    }

    /// <summary>A copy with a vignette.</summary>
    /// <param name="vignette">The vignette.</param>
    /// <returns>The copy.</returns>
    public DrawingFrameOperations WithVignette(FrameVignette vignette)
        => new DrawingFrameOperations(ToneCurve, Gamma, vignette, Bloom);

    /// <summary>A copy with a bloom: the layer's content blurred by a Gaussian of <paramref name="sigma"/> calibrated units, multiplied by <paramref name="gain"/> and ADDED to the content.</summary>
    /// <param name="sigma">The blur's standard deviation, calibrated units; a finite number above 0.</param>
    /// <param name="gain">What the blurred light is multiplied by before it is added.</param>
    /// <returns>The copy.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="sigma"/> is not a finite number above 0 or <paramref name="gain"/> is not finite.</exception>
    public DrawingFrameOperations WithBloom(float sigma, float gain)
        => new DrawingFrameOperations(ToneCurve, Gamma, Vignette, new FrameBloom(sigma, gain));

    /// <summary>A copy without the tone curve.</summary>
    /// <returns>The copy.</returns>
    public DrawingFrameOperations WithoutToneCurve() => new DrawingFrameOperations(null, Gamma, Vignette, Bloom);

    /// <summary>A copy without the gamma.</summary>
    /// <returns>The copy.</returns>
    public DrawingFrameOperations WithoutGamma() => new DrawingFrameOperations(ToneCurve, null, Vignette, Bloom);

    /// <summary>A copy without the vignette.</summary>
    /// <returns>The copy.</returns>
    public DrawingFrameOperations WithoutVignette() => new DrawingFrameOperations(ToneCurve, Gamma, null, Bloom);

    /// <summary>A copy without the bloom.</summary>
    /// <returns>The copy.</returns>
    public DrawingFrameOperations WithoutBloom() => new DrawingFrameOperations(ToneCurve, Gamma, Vignette, null);

    //Everything the operations change, as one value (the layer cache's stamp)
    internal ulong GetStateHash()
    {
        ulong hash = 0x452821E638D01377UL;
        if (ToneCurve.HasValue)
        {
            hash = DrawingElement.MixStamp(hash, 1UL);
            hash = DrawingElement.MixStamp(hash, Bits(ToneCurve.Value.K));
            hash = DrawingElement.MixStamp(hash, Bits(ToneCurve.Value.Gain));
        }
        if (Gamma.HasValue)
        {
            hash = DrawingElement.MixStamp(hash, 2UL);
            hash = DrawingElement.MixStamp(hash, Bits(Gamma.Value));
        }
        if (Vignette.HasValue)
        {
            FrameVignette v = Vignette.Value;
            hash = DrawingElement.MixStamp(hash, 3UL);
            hash = DrawingElement.MixStamp(hash, Bits(v.CenterX));
            hash = DrawingElement.MixStamp(hash, Bits(v.CenterY));
            hash = DrawingElement.MixStamp(hash, Bits(v.RadiusX));
            hash = DrawingElement.MixStamp(hash, Bits(v.RadiusY));
            hash = DrawingElement.MixStamp(hash, Bits(v.Strength));
            hash = DrawingElement.MixStamp(hash, Bits(v.Minimum));
        }
        if (Bloom.HasValue)
        {
            hash = DrawingElement.MixStamp(hash, 4UL);
            hash = DrawingElement.MixStamp(hash, Bits(Bloom.Value.Sigma));
            hash = DrawingElement.MixStamp(hash, Bits(Bloom.Value.Gain));
        }
        return hash;
    }

    private static ulong Bits(float value) => (ulong)(uint)BitConverter.SingleToInt32Bits(value);
}

/// <summary>
/// A tone curve of <see cref="DrawingFrameOperations"/>: <c>v / (1 + K v) * Gain</c> on each straight
/// colour channel.
/// </summary>
public readonly struct FrameToneCurve
{
    /// <summary>A tone curve.</summary>
    /// <param name="k">The shoulder strength.</param>
    /// <param name="gain">The final multiplier.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a value is not finite.</exception>
    public FrameToneCurve(float k, float gain)
    {
        if (!float.IsFinite(k)) { throw new ArgumentOutOfRangeException(nameof(k)); }
        if (!float.IsFinite(gain)) { throw new ArgumentOutOfRangeException(nameof(gain)); }
        K = k;
        Gain = gain;
    }

    /// <summary>The shoulder strength.</summary>
    public float K { get; }

    /// <summary>The final multiplier.</summary>
    public float Gain { get; }
}

/// <summary>
/// A vignette of <see cref="DrawingFrameOperations"/> (the planes' <c>ApplyVignette</c>): the colour
/// multiplied by <c>clamp(1 - Strength * (dx^2 + dy^2), Minimum, 1)</c> with
/// <c>dx = (x - CenterX) / RadiusX</c> and <c>dy = (y - CenterY) / RadiusY</c>, measured at each output
/// pixel's centre in the session's calibrated units.
/// </summary>
public readonly struct FrameVignette
{
    /// <summary>A vignette.</summary>
    /// <param name="centerX">The centre's x, calibrated units.</param>
    /// <param name="centerY">The centre's y, calibrated units.</param>
    /// <param name="radiusX">The horizontal radius, calibrated units (above 0).</param>
    /// <param name="radiusY">The vertical radius, calibrated units (above 0).</param>
    /// <param name="strength">How strongly the edges darken.</param>
    /// <param name="minimum">The least the colour is multiplied by (0 by default).</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when a radius is not a finite number above 0 or a value is not finite.</exception>
    public FrameVignette(float centerX, float centerY, float radiusX, float radiusY, float strength, float minimum = 0f)
    {
        if (!float.IsFinite(centerX)) { throw new ArgumentOutOfRangeException(nameof(centerX)); }
        if (!float.IsFinite(centerY)) { throw new ArgumentOutOfRangeException(nameof(centerY)); }
        if (!(radiusX > 0f) || !float.IsFinite(radiusX)) { throw new ArgumentOutOfRangeException(nameof(radiusX)); }
        if (!(radiusY > 0f) || !float.IsFinite(radiusY)) { throw new ArgumentOutOfRangeException(nameof(radiusY)); }
        if (!float.IsFinite(strength)) { throw new ArgumentOutOfRangeException(nameof(strength)); }
        if (!float.IsFinite(minimum)) { throw new ArgumentOutOfRangeException(nameof(minimum)); }
        CenterX = centerX;
        CenterY = centerY;
        RadiusX = radiusX;
        RadiusY = radiusY;
        Strength = strength;
        Minimum = minimum;
    }

    /// <summary>The centre's x, calibrated units.</summary>
    public float CenterX { get; }

    /// <summary>The centre's y, calibrated units.</summary>
    public float CenterY { get; }

    /// <summary>The horizontal radius, calibrated units.</summary>
    public float RadiusX { get; }

    /// <summary>The vertical radius, calibrated units.</summary>
    public float RadiusY { get; }

    /// <summary>How strongly the edges darken.</summary>
    public float Strength { get; }

    /// <summary>The least the colour is multiplied by.</summary>
    public float Minimum { get; }
}

/// <summary>
/// A bloom of <see cref="DrawingFrameOperations"/>: the layer's content blurred by a Gaussian of
/// <see cref="Sigma"/> calibrated units (premultiplied), multiplied by <see cref="Gain"/> and ADDED to
/// the content (colour added, alpha combined as <c>a + light.a * (1 - a)</c>). This is the
/// reference renderer's layer bloom - one blur times a gain, added - not
/// <c>CodeBrix.WebGpu.VR.Animation.Planes.DrawingPlaneImage.CreateBloom</c>'s downsampled sum of
/// blurs. On a layer that also has a glow (<see cref="DrawingEffects"/>) the bloom is not drawn.
/// </summary>
public readonly struct FrameBloom
{
    /// <summary>A bloom.</summary>
    /// <param name="sigma">The blur's standard deviation, calibrated units (above 0).</param>
    /// <param name="gain">What the blurred light is multiplied by before it is added.</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="sigma"/> is not a finite number above 0 or <paramref name="gain"/> is not finite.</exception>
    public FrameBloom(float sigma, float gain)
    {
        if (!(sigma > 0f) || !float.IsFinite(sigma)) { throw new ArgumentOutOfRangeException(nameof(sigma)); }
        if (!float.IsFinite(gain)) { throw new ArgumentOutOfRangeException(nameof(gain)); }
        Sigma = sigma;
        Gain = gain;
    }

    /// <summary>The blur's standard deviation, calibrated units.</summary>
    public float Sigma { get; }

    /// <summary>What the blurred light is multiplied by.</summary>
    public float Gain { get; }
}
