using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// A picture seen THROUGH WATER: every pixel of the layer (<c>DrawingLayer.Refraction</c>) or of
/// the session's live picture (<c>SessionRenderOptions.Refraction</c>) is taken from where the
/// water's slope bends the view, shaded by the slope, with optional glints and a caustic light.
/// <para>
/// HOW IT IS DRAWN: in the layer's post-process, per device pixel <c>p</c>: the water's slope
/// <c>s</c> at the pixel's place in the water's coordinates (see <see cref="WaterSource"/>); the
/// content is read at <c>p + J (strength s)</c> (<c>J</c> the water-to-device map; the offset is
/// limited to the processed region and at most 128 device pixels), then shading
/// <c>1 + shading (dot(n, l) - l.z)</c> with <c>n = normalize(-s, 1)</c> and <c>l</c> towards the light
/// (flat water: exactly 1); glints <c>amount pow(max(dot(reflect(-l, n), (0, 0, 1)), 0), sharpness)</c>
/// of their colour, added where the content is drawn; the caustic light - the caustics pattern at
/// the water point times the frequency and at <c>z = time x speed</c>, as <c>(v + 1) / 2</c>,
/// gathered by the curvature (<c>max(0, 1 - focus x strength x laplacian)</c>) - lighting the
/// content's own colour. Then the layer's reflection, frame operations, glow, shadow and transition
/// as without water. Strength 0 with no shading, glints or caustics leaves the picture unchanged.
/// </para>
/// <para>
/// LIMITS: a screen-space bend of the layer's own picture - nothing outside the layer is seen
/// through it; not a lens; layers and live session pictures only. It stays under the line and flat
/// looks and with effects off (it is a pass, like the frame operations).
/// </para>
/// </summary>
public sealed class WaterRefraction
{
    private WaterSource _source;

    /// <summary>A refraction through <paramref name="source"/> with the defaults (strength 12, shading 0.3, light from 225 degrees at 45; glints and caustics off; in the layer's drawing space).</summary>
    /// <param name="source">The water.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="source"/> is null.</exception>
    public WaterRefraction(WaterSource source)
    {
        _source = source ?? throw new ArgumentNullException(nameof(source));
    }

    /// <summary>The water.</summary>
    /// <exception cref="ArgumentNullException">Thrown when set to null.</exception>
    public WaterSource Source
    {
        get => _source;
        set => _source = value ?? throw new ArgumentNullException(nameof(value));
    }

    /// <summary>Water units the view moves per unit of slope (0: no bend). 12.</summary>
    public float Strength { get; set; } = 12f;

    /// <summary>How much slopes facing the light brighten and the others darken (0: no shading). 0.3.</summary>
    public float Shading { get; set; } = 0.3f;

    /// <summary>Degrees clockwise from +x on the screen the light comes FROM (225 = upper left). 225.</summary>
    public float LightAngle { get; set; } = 225f;

    /// <summary>Degrees above the water, above 0 and at most 90. 45.</summary>
    public float LightElevation { get; set; } = 45f;

    /// <summary>Sun glints on the slopes; <c>null</c> (the default) for none.</summary>
    public WaterGlints Glints { get; set; }

    /// <summary>The caustic light on what is seen through the water; <c>null</c> (the default) for none.</summary>
    public CausticLight Caustics { get; set; }

    /// <summary>
    /// True to place the water in the LAYER'S OWN space - its drawing space times its transform - so
    /// water pinned to a layer moves, turns and scales with it; false (the default) keeps it in the
    /// layer's drawing space. A layer has one water space: when its refraction and reflection
    /// disagree, the ripples of both follow this flag (the reflection's waterline its own). A
    /// session's refraction has no layer transform: the flag changes nothing there.
    /// </summary>
    public bool FollowsLayer { get; set; }

    /// <summary>A copy (the source is shared: it is immutable; glints and caustics are copied).</summary>
    /// <returns>The copy.</returns>
    public WaterRefraction Clone()
    {
        var copy = (WaterRefraction)MemberwiseClone();
        copy.Glints = Glints?.Clone();
        copy.Caustics = Caustics?.Clone();
        return copy;
    }

    /// <summary>Checks every value; the message names the one to change.</summary>
    /// <exception cref="ArgumentException">Thrown when a value is unusable.</exception>
    public void Validate()
    {
        foreach ((string name, float value) in new[] { ("Strength", Strength), ("Shading", Shading), ("LightAngle", LightAngle) })
        {
            if (!Single.IsFinite(value)) { throw new ArgumentException($"A refraction's {name} must be a finite number (it is {value})."); }
        }
        if (!(LightElevation > 0f && LightElevation <= 90f))
        {
            throw new ArgumentException($"A refraction's LightElevation must be above 0 and at most 90 degrees (it is {LightElevation}).");
        }
        if (Glints != null)
        {
            if (!(Single.IsFinite(Glints.Amount) && Glints.Amount >= 0f))
            {
                throw new ArgumentException($"Water glints' Amount must be a finite number of at least 0 (it is {Glints.Amount}).");
            }
            if (!(Single.IsFinite(Glints.Sharpness) && Glints.Sharpness > 0f))
            {
                throw new ArgumentException($"Water glints' Sharpness must be a finite number above 0 (it is {Glints.Sharpness}).");
            }
        }
        if (Caustics != null)
        {
            CausticLight c = Caustics;
            if (!(Single.IsFinite(c.Strength) && c.Strength >= 0f))
            {
                throw new ArgumentException($"A caustic light's Strength must be a finite number of at least 0 (it is {c.Strength}).");
            }
            if (!(Single.IsFinite(c.Frequency) && c.Frequency > 0f))
            {
                throw new ArgumentException($"A caustic light's Frequency must be a finite number above 0 (it is {c.Frequency}).");
            }
            if (!Single.IsFinite(c.Speed)) { throw new ArgumentException($"A caustic light's Speed must be a finite number (it is {c.Speed})."); }
            if (!(Single.IsFinite(c.Focus) && c.Focus >= 0f))
            {
                throw new ArgumentException($"A caustic light's Focus must be a finite number of at least 0 (it is {c.Focus}).");
            }
        }
    }

    //The direction TOWARDS a light that comes from `angle` degrees (clockwise from +x on the screen,
    //  y down) at `elevation` degrees above the water (computed in double)
    internal static void LightVector(float angle, float elevation, out float x, out float y, out float z)
    {
        double a = angle * (Math.PI / 180.0), e = elevation * (Math.PI / 180.0);
        x = (float)(Math.Cos(a) * Math.Cos(e));
        y = (float)(Math.Sin(a) * Math.Cos(e));
        z = (float)Math.Sin(e);
    }
}
