using System.Numerics;
using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One travelling (trochoidal, Gerstner) wave of an <see cref="OpenWaterWaves" /> sum. <c>new GerstnerWave()</c> has the
/// defaults (direction 0, wavelength 8, amplitude 0.15, steepness 0.5, phase 0, deep-water speed); set the parts you need
/// with an object initialiser. (<c>default(GerstnerWave)</c> has a wavelength of 0, which <see cref="OpenWaterWaves" />
/// refuses.)
/// </summary>
public readonly record struct GerstnerWave
{
    /// <summary>A wave with the defaults.</summary>
    public GerstnerWave()
    {
    }

    /// <summary>Where it travels: radians about +Y, from +X toward +Z. Default 0.</summary>
    public float Direction { get; init; }

    /// <summary>Crest to crest, scene units (above 0). Default 8.</summary>
    public float Wavelength { get; init; } = 8f;

    /// <summary>Crest height above still water, scene units. Default 0.15.</summary>
    public float Amplitude { get; init; } = 0.15f;

    /// <summary>
    /// 0 (a sine wave) to 1 (a trochoid: water moves on circles, the crests sharpen): the horizontal radius of the
    /// water's motion is <c>Steepness * Amplitude</c>. Default 0.5.
    /// </summary>
    public float Steepness { get; init; } = 0.5f;

    /// <summary>The phase at time 0, radians. Default 0.</summary>
    public float Phase { get; init; }

    /// <summary>
    /// The speed of the crests, scene units per second; null (the default): deep water,
    /// <c>sqrt(g * wavelength / (2 pi))</c> under the sum's gravity.
    /// </summary>
    public float? Speed { get; init; }
}

/// <summary>
/// One wave as a shader reads it: 32 bytes, two Vector4s, recomputed each frame by
/// <see cref="OpenWaterWaves.GetRecords" /> so the phase is exact for hours of running time (a float time on the GPU
/// would lose precision). The argument at a still-water point (x, z) is <c>k * dot(Direction.xy, (x, z)) - P</c>.
/// </summary>
[StructLayout(LayoutKind.Sequential)]
public readonly record struct GerstnerWaveRecord
{
    /// <summary>The bytes of one record.</summary>
    public const int Size = 32;

    /// <summary>Creates a record.</summary>
    /// <param name="direction">cos(direction), sin(direction), the wavenumber, the amplitude.</param>
    /// <param name="motion">The horizontal radius, the current phase, the wavelength, 0.</param>
    public GerstnerWaveRecord(Vector4 direction, Vector4 motion)
    {
        Direction = direction;
        Motion = motion;
    }

    /// <summary>cos(direction), sin(direction), the wavenumber <c>k = 2 pi / wavelength</c>, the amplitude.</summary>
    public Vector4 Direction { get; }

    /// <summary>
    /// The horizontal radius <c>steepness * amplitude</c>, the CURRENT phase <c>P = (omega t + phase) mod 2 pi</c>
    /// (radians), the wavelength, 0.
    /// </summary>
    public Vector4 Motion { get; }
}
