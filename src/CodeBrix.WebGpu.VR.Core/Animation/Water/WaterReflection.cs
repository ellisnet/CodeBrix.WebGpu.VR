using System;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// A mirrored copy of a layer below a WATERLINE, broken up by water and fading with distance,
/// drawn from the layer's own picture in its post-process (nothing is drawn twice). Set it with
/// <c>DrawingLayer.Reflection</c>.
/// <para>
/// The waterline <c>y = Line</c> is in the layer's DRAWING space (calibrated units under the camera
/// at the layer's parallax - not the layer's own transform, unless <see cref="FollowsLayer"/>), so a
/// camera that pans or rolls moves and tilts it with the layer; the mirror is the line
/// <c>y = Line + Gap</c>. For a pixel BELOW the waterline: the layer's content is read at its
/// mirror point moved by the water (<c>J (WaterStrength x slope)</c>, as a refraction), as the mean
/// of 6 taps along the mirrored vertical over <see cref="Streak"/> units, times
/// <c>Opacity x (1 - smoothstep(0, FadeDistance, distance below the line))</c>, its colour
/// multiplied by <c>mix(1, tint, tint alpha)</c>; the reflection goes UNDER the layer's content. It
/// mirrors the CONTENT, not the layer's glow or shadow. The processed region grows by the mirrored
/// part of the content box.
/// </para>
/// <para>
/// LIMITS: a flat mirror of the layer's 2D picture - no parallax, no reflection of OTHER layers;
/// the waterline is horizontal in the scene (tilted only by the camera's roll).
/// </para>
/// </summary>
public sealed class WaterReflection
{
    /// <summary>A reflection about the waterline <paramref name="line"/> with the defaults (gap 0, opacity 0.6, fade 300, tint (40, 70, 90, 90), streak 3, no water: a still mirror, water strength 10; in the layer's drawing space).</summary>
    /// <param name="line">The waterline's y, in the layer's drawing space (calibrated units).</param>
    public WaterReflection(float line)
    {
        Line = line;
    }

    /// <summary>The waterline's y, in the layer's drawing space (calibrated units).</summary>
    public float Line { get; set; }

    /// <summary>The mirror sits this much LOWER than the waterline (things set back from the shore), units. 0.</summary>
    public float Gap { get; set; }

    /// <summary>The reflection's opacity at the waterline, 0..1. 0.6.</summary>
    public float Opacity { get; set; } = 0.6f;

    /// <summary>Units below the line where it has faded out, above 0. 300.</summary>
    public float FadeDistance { get; set; } = 300f;

    /// <summary>Multiplied into the reflection's colour; its alpha is how much (the water's colour). (40, 70, 90, 90).</summary>
    public Color Tint { get; set; } = Color.FromRgba(40, 70, 90, 90);

    /// <summary>A vertical smear, units (still water 0; a breeze 6), at least 0. 3.</summary>
    public float Streak { get; set; } = 3f;

    /// <summary>What breaks the mirror up: ripples or a height picture; <c>null</c> (the default) for a still mirror.</summary>
    public WaterSource Water { get; set; }

    /// <summary>Water units the mirrored view moves per unit of slope. 10.</summary>
    public float WaterStrength { get; set; } = 10f;

    /// <summary>
    /// True to place the waterline (and the reflection's water) in the LAYER'S OWN space - its drawing
    /// space times its transform; false (the default) keeps them in the layer's drawing space. When
    /// the layer also has a refraction whose flag differs, the ripples of both follow the
    /// refraction's flag, while the waterline always follows this one.
    /// </summary>
    public bool FollowsLayer { get; set; }

    /// <summary>A copy (the water source is shared: it is immutable).</summary>
    /// <returns>The copy.</returns>
    public WaterReflection Clone() => (WaterReflection)MemberwiseClone();

    /// <summary>Checks every value; the message names the one to change.</summary>
    /// <exception cref="ArgumentException">Thrown when a value is unusable.</exception>
    public void Validate()
    {
        foreach ((string name, float value) in new[] { ("Line", Line), ("Gap", Gap), ("WaterStrength", WaterStrength) })
        {
            if (!Single.IsFinite(value)) { throw new ArgumentException($"A reflection's {name} must be a finite number (it is {value})."); }
        }
        if (!(Opacity >= 0f && Opacity <= 1f)) { throw new ArgumentException($"A reflection's Opacity must be 0..1 (it is {Opacity})."); }
        if (!(Single.IsFinite(FadeDistance) && FadeDistance > 0f))
        {
            throw new ArgumentException($"A reflection's FadeDistance must be a finite number above 0 (it is {FadeDistance}).");
        }
        if (!(Single.IsFinite(Streak) && Streak >= 0f))
        {
            throw new ArgumentException($"A reflection's Streak must be a finite number of at least 0 (it is {Streak}).");
        }
    }
}
