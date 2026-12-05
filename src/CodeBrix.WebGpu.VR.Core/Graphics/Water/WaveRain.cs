using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// Rain on a <see cref="WaveField" />: <see cref="Rate" /> drops per simulated second at seeded places, sizes and depths.
/// The drops are numbered from the field's creation or last reset; drop n's place, radius and depth are a pure function of
/// (<see cref="Seed" />, n). A long frame never saves up a downpour (at most one second's worth at once).
/// <c>new WaveRain()</c> has the defaults.
/// </summary>
public readonly record struct WaveRain
{
    /// <summary>Rain with the defaults.</summary>
    public WaveRain()
    {
    }

    /// <summary>Drops per simulated second (0: none). Default 1.5.</summary>
    public float Rate { get; init; } = 1.5f;

    /// <summary>The smallest and largest drop radius, field units. Default (0.04, 0.08).</summary>
    public (float Min, float Max) Radius { get; init; } = (0.04f, 0.08f);

    /// <summary>The smallest and largest depth, field units. Default (0.01, 0.03).</summary>
    public (float Min, float Max) Depth { get; init; } = (0.01f, 0.03f);

    /// <summary>Where drops fall: the (min, max) corners in field units; null (the default) = the whole field.</summary>
    public (Vector2 Min, Vector2 Max)? Area { get; init; }

    /// <summary>The seed. Default 1.</summary>
    public uint Seed { get; init; } = 1;
}
