using System;
using System.Collections.Generic;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// A slow swell of travelling waves under a <see cref="RippleField"/>'s drops: at most
/// <see cref="MaxWaves"/> <see cref="SwellWave"/>s summed. A pure function of the time like the rest
/// of the field. Immutable (the waves are copied in and out).
/// </summary>
public sealed class RippleSwell
{
    /// <summary>The most waves a swell holds (every pixel of the water loops over them).</summary>
    public const int MaxWaves = 8;

    private readonly SwellWave[] _waves;

    /// <summary>A swell of the given waves (copied).</summary>
    /// <param name="waves">The waves, at most <see cref="MaxWaves"/>.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="waves"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown when there are too many waves, a wave is null, or a wave's value is unusable (the message names the wave).</exception>
    public RippleSwell(IEnumerable<SwellWave> waves)
    {
        if (waves == null) { throw new ArgumentNullException(nameof(waves)); }
        var list = new List<SwellWave>();
        foreach (SwellWave w in waves)
        {
            if (w == null) { throw new ArgumentException("A swell's waves must not be null.", nameof(waves)); }
            list.Add(w.Clone());
        }
        if (list.Count > MaxWaves)
        {
            throw new ArgumentException($"A swell holds at most {MaxWaves} waves (it has {list.Count}); combine or drop some.", nameof(waves));
        }
        for (int i = 0; i < list.Count; i++)
        {
            SwellWave w = list[i];
            if (!(Single.IsFinite(w.Wavelength) && w.Wavelength > 0f))
            {
                throw new ArgumentException($"Swell wave {i}: the wavelength must be a finite number above 0 (it is {w.Wavelength}).", nameof(waves));
            }
            if (!(Single.IsFinite(w.Angle) && Single.IsFinite(w.Height) && Single.IsFinite(w.Speed) && Single.IsFinite(w.Phase)))
            {
                throw new ArgumentException($"Swell wave {i}: the angle, height, speed and phase must be finite numbers.", nameof(waves));
            }
        }
        _waves = list.ToArray();
    }

    /// <summary>Copies of the waves.</summary>
    public IReadOnlyList<SwellWave> Waves
    {
        get
        {
            var copy = new SwellWave[_waves.Length];
            for (int i = 0; i < copy.Length; i++) { copy[i] = _waves[i].Clone(); }
            return copy;
        }
    }

    /// <summary>
    /// A gentle swell of FOUR seeded waves around a main direction drawn from the seed: wave 0 travels
    /// that way with <paramref name="wavelength"/>; waves 1 to 3 turn up to 50 degrees either side and
    /// have 0.55 to 1.45 times the wavelength. Each travels at a quarter of its own wavelength per
    /// second times <c>sqrt(its wavelength / wavelength)</c> (longer waves are faster, as on water),
    /// with a seeded phase; the heights are shared out in proportion to the wavelengths so that the
    /// four together never exceed <paramref name="height"/>. The draws, from
    /// <c>new DrawingRandom(seed)</c>, in order: the main angle (0..360), then per wave 1..3 its turn
    /// and its wavelength factor, then the four phases.
    /// </summary>
    /// <param name="seed">The seed.</param>
    /// <param name="wavelength">The main wavelength, calibrated units.</param>
    /// <param name="height">The four waves' heights together, calibrated units.</param>
    /// <returns>The swell.</returns>
    /// <exception cref="ArgumentException">Thrown when the values make an unusable wave.</exception>
    public static RippleSwell Gentle(long seed, float wavelength, float height)
    {
        var random = new DrawingRandom(seed);
        double main = random.Uniform(0.0, 360.0);
        var angles = new[] { main, main, main, main };
        var factors = new[] { 1.0, 1.0, 1.0, 1.0 };
        for (int i = 1; i < 4; i++)
        {
            angles[i] = main + random.Uniform(-50.0, 50.0);
            factors[i] = random.Uniform(0.55, 1.45);
        }
        double total = factors[0] + factors[1] + factors[2] + factors[3];
        var waves = new SwellWave[4];
        for (int i = 0; i < 4; i++)
        {
            double lambda = wavelength * factors[i];
            double angle = angles[i] % 360.0;
            if (angle < 0.0) { angle += 360.0; }
            waves[i] = new SwellWave
            {
                Angle = (float)angle,
                Wavelength = (float)lambda,
                Height = (float)(height * factors[i] / total),
                Speed = (float)(0.25 * lambda * Math.Sqrt(factors[i])),
                Phase = (float)random.Uniform(0.0, 2.0 * Math.PI),
            };
        }
        return new RippleSwell(waves);
    }

    //The waves' records at a time: [k dx, k dy, height, phase now], the phase in double reduced to 0..2 pi
    internal void AppendRecords(double seconds, List<float> records)
    {
        foreach (SwellWave w in _waves)
        {
            double k = (2.0 * Math.PI) / w.Wavelength;
            double angle = w.Angle * (Math.PI / 180.0);
            double phase = (w.Phase - (k * w.Speed * seconds)) % (2.0 * Math.PI);
            if (phase < 0.0) { phase += 2.0 * Math.PI; }
            records.Add((float)(k * Math.Cos(angle)));
            records.Add((float)(k * Math.Sin(angle)));
            records.Add(w.Height);
            records.Add((float)phase);
        }
    }

    internal int Count => _waves.Length;
}
