using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Water;

/// <summary>One wave's numbers as the formulas use them.</summary>
/// <param name="Direction">The unit direction of travel in (x, z).</param>
/// <param name="K">The wavenumber <c>2 pi / wavelength</c>.</param>
/// <param name="Amplitude">The crest height.</param>
/// <param name="Horizontal">The horizontal radius <c>steepness * amplitude</c>.</param>
/// <param name="Omega">The angular frequency (radians per second), in double.</param>
/// <param name="Phase">The phase at time 0, radians.</param>
/// <param name="Wavelength">Crest to crest.</param>
internal readonly record struct ResolvedWave(Vector2 Direction, float K, float Amplitude, float Horizontal, double Omega, float Phase, float Wavelength);

/// <summary>
/// The open-water waves' arithmetic on the CPU (the WebPlatform graphics crate's gerstner_math.rs): each wave's numbers,
/// its CURRENT PHASE in double, the Gerstner (trochoidal) displacement of a still-water point, the tangents and the
/// analytic normal, the Jacobian of the horizontal motion (the loop check) and the inversion that finds the surface above
/// a horizontal point. The water surface's shader uses the same formulas on the records of
/// <see cref="OpenWaterWaves.GetRecords" /> - keep them in step.
/// </summary>
/// <remarks>
/// For a wave with unit direction D (in x, z), wavenumber k, amplitude A, horizontal radius H and current phase P, the
/// still-water point (x, z) has the argument <c>a = k (D . (x, z)) - P</c> and moves by
/// <c>(-H D.x sin a, A cos a, -H D.z sin a)</c>, summed over the waves (a crest where a = 0, moving along D).
/// </remarks>
internal static class GerstnerMath
{
    /// <summary>The numbers of <paramref name="wave" /> under <paramref name="gravity" />.</summary>
    /// <param name="wave">The wave.</param>
    /// <param name="gravity">Scene units per second squared.</param>
    /// <returns>The resolved wave.</returns>
    public static ResolvedWave Resolve(in GerstnerWave wave, float gravity)
    {
        double k = Math.Tau / wave.Wavelength;
        double speed = wave.Speed.HasValue ? wave.Speed.Value : Math.Sqrt(gravity / k);
        return new ResolvedWave(new Vector2(MathF.Cos(wave.Direction), MathF.Sin(wave.Direction)), (float)k, wave.Amplitude, wave.Steepness * wave.Amplitude, speed * k, wave.Phase, wave.Wavelength);
    }

    /// <summary>Euclidean remainder of doubles (Rust's <c>rem_euclid</c>): in 0..<paramref name="divisor" />.</summary>
    /// <param name="value">The value.</param>
    /// <param name="divisor">The divisor.</param>
    /// <returns>The remainder.</returns>
    public static double RemEuclid(double value, double divisor)
    {
        double r = value % divisor;
        return r < 0 ? r + Math.Abs(divisor) : r;
    }

    /// <summary>The wave's CURRENT PHASE <c>(omega t + phase) mod 2 pi</c>, in double (exact for hours of running time).</summary>
    /// <param name="wave">The wave.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The phase.</returns>
    public static double CurrentPhase(in ResolvedWave wave, double seconds) => RemEuclid((wave.Omega * seconds) + wave.Phase, Math.Tau);

    /// <summary>Every wave's current phase into <paramref name="phases" />.</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="seconds">The time.</param>
    /// <param name="phases">Receives the phases (at least as long as the waves).</param>
    public static void Phases(IReadOnlyList<ResolvedWave> waves, double seconds, Span<float> phases)
    {
        for (int index = 0; index < waves.Count; index++) phases[index] = (float)CurrentPhase(waves[index], seconds);
    }

    /// <summary>Every wave's current phase (a new array).</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="seconds">The time.</param>
    /// <returns>The phases.</returns>
    public static float[] Phases(IReadOnlyList<ResolvedWave> waves, double seconds)
    {
        float[] phases = new float[waves.Count];
        Phases(waves, seconds, phases);
        return phases;
    }

    private static float Argument(in ResolvedWave wave, float phase, Vector2 p) => (wave.K * Vector2.Dot(wave.Direction, p)) - phase;

    /// <summary>How far the still-water point <paramref name="p" /> = (x, z) has moved: (x, height, z).</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="phases">Their current phases.</param>
    /// <param name="p">The still-water point.</param>
    /// <returns>The displacement.</returns>
    public static Vector3 Displacement(IReadOnlyList<ResolvedWave> waves, ReadOnlySpan<float> phases, Vector2 p)
    {
        Vector3 d = Vector3.Zero;
        for (int index = 0; index < waves.Count; index++)
        {
            ResolvedWave w = waves[index];
            (float s, float c) = MathF.SinCos(Argument(w, phases[index], p));
            d += new Vector3(-w.Horizontal * w.Direction.X * s, w.Amplitude * c, -w.Horizontal * w.Direction.Y * s);
        }

        return d;
    }

    /// <summary>The surface's tangents at the still-water point <paramref name="p" />: the derivatives of the moved point along x and along z.</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="phases">Their current phases.</param>
    /// <param name="p">The still-water point.</param>
    /// <returns>The two tangents.</returns>
    public static (Vector3 X, Vector3 Z) Tangents(IReadOnlyList<ResolvedWave> waves, ReadOnlySpan<float> phases, Vector2 p)
    {
        Vector3 tx = Vector3.UnitX;
        Vector3 tz = Vector3.UnitZ;
        for (int index = 0; index < waves.Count; index++)
        {
            ResolvedWave w = waves[index];
            (float s, float c) = MathF.SinCos(Argument(w, phases[index], p));
            float dx = w.Direction.X;
            float dz = w.Direction.Y;
            float hk = w.Horizontal * w.K * c;
            float ak = w.Amplitude * w.K * s;
            tx += new Vector3(-hk * dx * dx, -ak * dx, -hk * dx * dz);
            tz += new Vector3(-hk * dx * dz, -ak * dz, -hk * dz * dz);
        }

        return (tx, tz);
    }

    /// <summary>The unit normal (pointing up) of the surface at the still-water point <paramref name="p" />.</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="phases">Their current phases.</param>
    /// <param name="p">The still-water point.</param>
    /// <returns>The normal (+Y when it cannot be worked out).</returns>
    public static Vector3 Normal(IReadOnlyList<ResolvedWave> waves, ReadOnlySpan<float> phases, Vector2 p)
    {
        (Vector3 tx, Vector3 tz) = Tangents(waves, phases, p);
        return NormalizeOr(Vector3.Cross(tz, tx), Vector3.UnitY);
    }

    /// <summary>The Jacobian determinant of the horizontal motion at <paramref name="p" /> (above 0: the surface does not loop over itself there).</summary>
    /// <param name="waves">The waves.</param>
    /// <param name="phases">Their current phases.</param>
    /// <param name="p">The still-water point.</param>
    /// <returns>The determinant.</returns>
    public static float Jacobian(IReadOnlyList<ResolvedWave> waves, ReadOnlySpan<float> phases, Vector2 p)
    {
        (Vector3 tx, Vector3 tz) = Tangents(waves, phases, p);
        return (tx.X * tz.Z) - (tx.Z * tz.X);
    }

    /// <summary>The sum of <c>H k</c> over the waves: the Jacobian is at least 1 minus this, so at most 1 means no wave combination loops.</summary>
    /// <param name="waves">The waves.</param>
    /// <returns>The factor.</returns>
    public static float LoopFactor(IReadOnlyList<ResolvedWave> waves)
    {
        float sum = 0f;
        for (int index = 0; index < waves.Count; index++) sum += waves[index].Horizontal * waves[index].K;
        return sum;
    }

    /// <summary>
    /// The still-water point that moves to the horizontal point <paramref name="target" /> (Newton's method on the
    /// horizontal motion, six steps from the target; a fixed-point step where the Jacobian is nearly 0).
    /// </summary>
    /// <param name="waves">The waves.</param>
    /// <param name="phases">Their current phases.</param>
    /// <param name="target">The horizontal point.</param>
    /// <returns>The still-water point.</returns>
    public static Vector2 StillPoint(IReadOnlyList<ResolvedWave> waves, ReadOnlySpan<float> phases, Vector2 target)
    {
        Vector2 p = target;
        for (int iteration = 0; iteration < 6; iteration++)
        {
            Vector3 d = Displacement(waves, phases, p);
            Vector2 error = p + new Vector2(d.X, d.Z) - target;
            (Vector3 tx, Vector3 tz) = Tangents(waves, phases, p);
            float det = (tx.X * tz.Z) - (tx.Z * tz.X);
            if (MathF.Abs(det) < 1e-4f)
            {
                p = target - new Vector2(d.X, d.Z);
                continue;
            }

            Vector2 step = new Vector2((tz.Z * error.X) - (tz.X * error.Y), (-tx.Z * error.X) + (tx.X * error.Y)) / det;
            p -= step;
        }

        return p;
    }

    /// <summary>A unit vector, or <paramref name="fallback" /> when the length is zero or not finite (glam's <c>normalize_or</c>).</summary>
    /// <param name="value">The vector.</param>
    /// <param name="fallback">The fallback.</param>
    /// <returns>The unit vector or the fallback.</returns>
    public static Vector3 NormalizeOr(Vector3 value, Vector3 fallback)
    {
        float length = value.Length();
        float inverse = 1f / length;
        return float.IsFinite(inverse) && inverse > 0f ? value * inverse : fallback;
    }
}
