using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics.Water;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// OPEN-WATER WAVES: a sum of up to <see cref="MaxWaves" /> travelling trochoidal (Gerstner) waves that moves a water
/// surface (its vertices) and gives its normals (per pixel), an EXACT FUNCTION OF TIME (pause, speed changes and seeks
/// all show the right waves); usable alone (lakes, the sea) or on top of a <see cref="WaveField" /> (heights and slopes
/// add). The CPU twin (<see cref="HeightAt" />, <see cref="NormalAt" />) floats things on it without any GPU readback.
/// Immutable.
/// </summary>
/// <remarks>
/// Scene units are metres for the gravity (9.81; <see cref="WithGravity" /> changes how fast deep-water waves travel).
/// The phases are computed in double, so the waves stay exact after hours of running time.
/// LIMITS: repetition shows with few waves (8 to 16 seeded waves hide it at normal viewing); no breaking, whitecaps, foam
/// or spray; deep-water dispersion only (waves do not slow or steepen near a shore); they pass THROUGH islands and walls
/// (a formula: a wave field is what reflects); not an FFT ocean.
/// </remarks>
public sealed class OpenWaterWaves : IEquatable<OpenWaterWaves>
{
    /// <summary>The most waves in one sum.</summary>
    public const int MaxWaves = 16;

    /// <summary>Gravity in scene units per second squared when the scene unit is a metre.</summary>
    public const float EarthGravity = 9.81f;

    /// <summary>A wave shorter than this many grid cells of the surface that draws it is left out of the vertex displacement (it would alias between vertices) and kept in the normals.</summary>
    public const float DisplacementCells = 4f;

    private readonly GerstnerWave[] waves;
    private readonly ResolvedWave[] resolved;

    /// <summary>The sum of <paramref name="waves" /> under Earth's gravity.</summary>
    /// <param name="waves">The waves.</param>
    /// <exception cref="ArgumentException">
    /// More than <see cref="MaxWaves" /> waves, a wavelength that is not above 0, a negative amplitude, a steepness outside
    /// 0 to 1, a speed that is not above 0, or waves that together would loop over themselves (the sum of
    /// steepness x k x amplitude above 1; the message gives the factor to scale the steepness by).
    /// </exception>
    public OpenWaterWaves(IEnumerable<GerstnerWave> waves)
        : this(Check(waves), EarthGravity)
    {
        float factor = GerstnerMath.LoopFactor(resolved);
        if (factor > 1f)
        {
            throw new ArgumentException(
                "These waves would loop over themselves: the sum of steepness x k x amplitude (k = 2 pi / wavelength) is " + factor.ToString("F3", CultureInfo.InvariantCulture)
                + ", above 1. Scale every steepness by at most " + (1f / factor).ToString("F3", CultureInfo.InvariantCulture) + ", or lower the amplitudes.",
                nameof(waves));
        }
    }

    private OpenWaterWaves(GerstnerWave[] waves, float gravity)
    {
        this.waves = waves;
        Gravity = gravity;
        resolved = new ResolvedWave[waves.Length];
        for (int index = 0; index < waves.Length; index++) resolved[index] = GerstnerMath.Resolve(waves[index], gravity);
    }

    /// <summary>The waves.</summary>
    public IReadOnlyList<GerstnerWave> Waves => waves;

    /// <summary>The gravity in scene units per second squared (9.81 unless changed).</summary>
    public float Gravity { get; }

    /// <summary>The highest the surface can rise (the sum of the amplitudes).</summary>
    public float MaxHeight
    {
        get
        {
            float sum = 0f;
            foreach (GerstnerWave wave in waves) sum += wave.Amplitude;
            return sum;
        }
    }

    /// <summary>The resolved waves (the shader's numbers).</summary>
    internal IReadOnlyList<ResolvedWave> Resolved => resolved;

    /// <summary>
    /// A SEEDED WIND SEA: <paramref name="count" /> waves (1 to 16; 8 is a good start) travelling within +-60 degrees of
    /// the wind's <paramref name="direction" /> (radians about +Y, from +X toward +Z), with frequencies spread over 0.8 to
    /// 2.4 times the Pierson-Moskowitz peak for <paramref name="windSpeed" /> (metres per second; the peak wavelength is
    /// about <c>0.83 * windSpeed^2</c> metres) and amplitudes from that spectrum, steepness 0.7 scaled down so nothing
    /// loops. Scene units are metres (gravity 9.81). A wind of 0 or less gives flat water (no waves). The same arguments
    /// give the same sea.
    /// </summary>
    /// <param name="direction">The wind's direction.</param>
    /// <param name="windSpeed">The wind speed.</param>
    /// <param name="count">The number of waves.</param>
    /// <param name="seed">The seed.</param>
    /// <returns>The waves.</returns>
    public static OpenWaterWaves FromWind(float direction, float windSpeed, int count, uint seed)
    {
        double g = EarthGravity;
        if (!(windSpeed > 0f && float.IsFinite(windSpeed))) return new OpenWaterWaves(Array.Empty<GerstnerWave>(), EarthGravity);
        uint n = (uint)Math.Clamp(count, 1, MaxWaves);
        double peak = 0.877 * g / windSpeed;
        double band = 1.6 * peak / n;
        float spread = 60f * (MathF.PI / 180f);
        GerstnerWave[] made = new GerstnerWave[n];
        for (uint i = 0; i < n; i++)
        {
            double R(uint dimension) => WaveRainMath.Random(seed, i, dimension);
            double u = (i + 0.5 + (0.8 * (R(0) - 0.5))) / n;
            double omega = peak * (0.8 + (1.6 * u));
            double spectrum = 0.0081 * g * g / Math.Pow(omega, 5) * Math.Exp(-1.25 * Math.Pow(peak / omega, 4));
            made[i] = new GerstnerWave
            {
                Direction = direction + (((2f * (float)R(1)) - 1f) * spread),
                Wavelength = (float)(Math.Tau * g / (omega * omega)),
                Amplitude = (float)Math.Sqrt(2.0 * spectrum * band),
                Steepness = 0.7f,
                Phase = (float)(Math.Tau * R(2)),
                Speed = null,
            };
        }

        float factor = GerstnerMath.LoopFactor(new OpenWaterWaves(made, EarthGravity).resolved);
        if (factor > 0.9f)
        {
            for (int index = 0; index < made.Length; index++) made[index] = made[index] with { Steepness = made[index].Steepness * (0.9f / factor) };
        }

        return new OpenWaterWaves(made, EarthGravity);
    }

    /// <summary>
    /// The same waves under another gravity (scene units per second squared; for a scene whose unit is not a metre):
    /// deep-water waves travel at <c>sqrt(g * wavelength / (2 pi))</c>. A value that is not above 0 returns this sum.
    /// </summary>
    /// <param name="gravity">The gravity.</param>
    /// <returns>The waves under that gravity.</returns>
    public OpenWaterWaves WithGravity(float gravity) => gravity > 0f && float.IsFinite(gravity) ? new OpenWaterWaves(waves, gravity) : this;

    /// <summary>Where the still-water point (x, z) is at a time: its horizontal and vertical displacement (x, height, z).</summary>
    /// <param name="x">World x of the still-water point.</param>
    /// <param name="z">World z of the still-water point.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The displacement.</returns>
    public Vector3 DisplacementAt(float x, float z, double seconds)
    {
        Span<float> phases = stackalloc float[MaxWaves];
        GerstnerMath.Phases(resolved, seconds, phases);
        return GerstnerMath.Displacement(resolved, phases, new Vector2(x, z));
    }

    /// <summary>The unit normal of the surface ABOVE the horizontal point (x, z) at a time (as <see cref="HeightAt" />) - to tilt a floating thing.</summary>
    /// <param name="x">World x.</param>
    /// <param name="z">World z.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The normal.</returns>
    public Vector3 NormalAt(float x, float z, double seconds)
    {
        Span<float> phases = stackalloc float[MaxWaves];
        GerstnerMath.Phases(resolved, seconds, phases);
        Vector2 still = GerstnerMath.StillPoint(resolved, phases, new Vector2(x, z));
        return GerstnerMath.Normal(resolved, phases, still);
    }

    /// <summary>
    /// The surface's height ABOVE the horizontal point (x, z) at a time (the displacement inverted: the still-water point
    /// that moves to (x, z) is found first) - to float things.
    /// </summary>
    /// <param name="x">World x.</param>
    /// <param name="z">World z.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The height above still water.</returns>
    public float HeightAt(float x, float z, double seconds)
    {
        Span<float> phases = stackalloc float[MaxWaves];
        GerstnerMath.Phases(resolved, seconds, phases);
        Vector2 still = GerstnerMath.StillPoint(resolved, phases, new Vector2(x, z));
        return GerstnerMath.Displacement(resolved, phases, still).Y;
    }

    /// <summary>
    /// The waves as a shader reads them at a time (<see cref="GerstnerWaveRecord" />: one per wave, the phases computed in
    /// double here). Write them into a uniform each frame.
    /// </summary>
    /// <param name="seconds">The time.</param>
    /// <returns>The records.</returns>
    public GerstnerWaveRecord[] GetRecords(double seconds)
    {
        GerstnerWaveRecord[] records = new GerstnerWaveRecord[resolved.Length];
        WriteRecords(seconds, records);
        return records;
    }

    /// <summary>The records of <see cref="GetRecords" /> into <paramref name="destination" /> (no allocation).</summary>
    /// <param name="seconds">The time.</param>
    /// <param name="destination">Receives the records (at most its length).</param>
    /// <returns>How many were written.</returns>
    public int WriteRecords(double seconds, Span<GerstnerWaveRecord> destination)
    {
        int count = Math.Min(resolved.Length, destination.Length);
        for (int index = 0; index < count; index++)
        {
            ResolvedWave w = resolved[index];
            destination[index] = new GerstnerWaveRecord(
                new Vector4(w.Direction.X, w.Direction.Y, w.K, w.Amplitude),
                new Vector4(w.Horizontal, (float)GerstnerMath.CurrentPhase(w, seconds), w.Wavelength, 0f));
        }

        return count;
    }

    /// <summary>
    /// True when a wave of <paramref name="wavelength" /> moves the vertices of a surface grid whose cells are
    /// <paramref name="gridCell" /> scene units (<see cref="DisplacementCells" /> cells or longer); shorter waves only shade
    /// the normals.
    /// </summary>
    /// <param name="wavelength">The wavelength.</param>
    /// <param name="gridCell">The grid's cell.</param>
    /// <returns>True when it displaces the grid.</returns>
    public static bool DisplacesGrid(float wavelength, float gridCell) => wavelength >= DisplacementCells * gridCell;

    /// <summary>
    /// How much of a wave's normal is kept where one pixel covers <paramref name="pixelFootprint" /> scene units: 0 for a
    /// wavelength of two pixels or less, 1 from four pixels, smooth between (no shimmer far away).
    /// </summary>
    /// <param name="wavelength">The wavelength.</param>
    /// <param name="pixelFootprint">Scene units per pixel.</param>
    /// <returns>The fade.</returns>
    public static float NormalFade(float wavelength, float pixelFootprint)
    {
        if (pixelFootprint <= 0f) return 1f;
        float x = Math.Clamp(((wavelength / pixelFootprint) - 2f) / 2f, 0f, 1f);
        return x * x * (3f - (2f * x));
    }

    /// <inheritdoc />
    public bool Equals(OpenWaterWaves other) => other != null && Gravity == other.Gravity && waves.SequenceEqual(other.waves);

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is OpenWaterWaves other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode()
    {
        HashCode hash = default;
        hash.Add(Gravity);
        foreach (GerstnerWave wave in waves) hash.Add(wave);
        return hash.ToHashCode();
    }

    private static GerstnerWave[] Check(IEnumerable<GerstnerWave> waves)
    {
        ArgumentNullException.ThrowIfNull(waves);
        GerstnerWave[] list = waves.ToArray();
        if (list.Length > MaxWaves) throw new ArgumentException("Open-water waves take at most " + MaxWaves + " waves; " + list.Length + " were given.", nameof(waves));
        for (int i = 0; i < list.Length; i++)
        {
            GerstnerWave w = list[i];
            if (!(w.Wavelength > 0f && float.IsFinite(w.Wavelength))) throw new ArgumentException("Wave " + i + "'s wavelength must be above 0; it is " + WaveMath.Format(w.Wavelength) + ".", nameof(waves));
            if (!(w.Amplitude >= 0f && float.IsFinite(w.Amplitude))) throw new ArgumentException("Wave " + i + "'s amplitude must be 0 or more; it is " + WaveMath.Format(w.Amplitude) + ".", nameof(waves));
            if (!(w.Steepness >= 0f && w.Steepness <= 1f)) throw new ArgumentException("Wave " + i + "'s steepness must be 0 to 1; it is " + WaveMath.Format(w.Steepness) + ".", nameof(waves));
            if (w.Speed.HasValue && !(w.Speed.Value > 0f && float.IsFinite(w.Speed.Value))) throw new ArgumentException("Wave " + i + "'s speed must be above 0 (or null for deep water); it is " + WaveMath.Format(w.Speed.Value) + ".", nameof(waves));
        }

        return list;
    }
}
