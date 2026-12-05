using System;
using System.Collections.Generic;
using System.Globalization;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Water;

/// <summary>The per-step numbers of a field's step, from its options.</summary>
/// <param name="Dt">The step in seconds.</param>
/// <param name="Cell">The cell size in field units.</param>
/// <param name="Wx"><c>(c dt / cell.x)^2</c>.</param>
/// <param name="Wy"><c>(c dt / cell.y)^2</c>.</param>
/// <param name="Kept">The velocity kept per step.</param>
/// <param name="Level">The mean level kept per step.</param>
/// <param name="Sponge">The outermost per-step damping of an absorbing band.</param>
/// <param name="Shore">The per-step damping of a mask value of 1.</param>
/// <param name="Edge">0 reflect, 1 absorb, 2 wrap.</param>
/// <param name="Band">The absorbing band's width in cells (0 unless absorbing).</param>
internal readonly record struct WaveCoefficients(float Dt, Vector2 Cell, float Wx, float Wy, float Kept, float Level, float Sponge, float Shore, uint Edge, uint Band);

/// <summary>What one update does: the steps, the interpolation fraction, the disturbances.</summary>
internal sealed class WaveUpdatePlan
{
    /// <summary>The steps to run (0: only a new picture, for the interpolation).</summary>
    public int Steps { get; init; }

    /// <summary>The time carried over, as a fraction of a step (0..1).</summary>
    public float Fraction { get; init; }

    /// <summary>The drops: x, y, radius, depth.</summary>
    public List<Vector4> Drops { get; init; } = new List<Vector4>();

    /// <summary>The wake stretches: (a.xy, b.xy), (radius, strength, bob depth, 0).</summary>
    public List<(Vector4 Ends, Vector4 Look)> Wakes { get; init; } = new List<(Vector4, Vector4)>();

    /// <summary>True when nothing is pressed this update.</summary>
    public bool IsCalm => Drops.Count == 0 && Wakes.Count == 0;
}

/// <summary>
/// The wave field's arithmetic on the CPU (the WebPlatform graphics crate's wave_math.rs): the step's weights and damping,
/// the fixed-rate step count, the neighbour rule per edge and mask, the drop's Gaussian, the wake's pressed path, the
/// absorbing band and the picture (slopes, Laplacian, interpolation). The SAME formulas as the native wave field's
/// shader - keep the two in step.
/// </summary>
/// <remarks>
/// THE STEP, per cell (h now, p the step before, L/R/U/D the neighbours):
/// <c>next = level * h + kept' * (h - p) + wx * (L + R - 2h) + wy * (U + D - 2h)</c> with
/// <c>kept' = kept * (1 - shore * m) * (1 - sponge)</c>: a mask value m below solid (shallows) and an absorbing band damp
/// the VELOCITY further (damping the height itself would act as a spring that reflects waves instead of swallowing them);
/// solid cells write 0. <c>wx = (c dt / cell.x)^2</c>, <c>kept = damping^(2 dt)</c> (the VELOCITY kept per step, so every
/// wave's height falls to damping in one second), <c>level = 1 - (1 - sqrt(kept))^2 / 4</c> (a slow, never oscillating
/// return of the mean level to 0). Stable while <c>wx + wy &lt;= 0.5</c>.
/// </remarks>
internal static class WaveMath
{
    /// <summary>A mask value from which a cell counts as solid (land).</summary>
    public const float Solid = 0.99f;

    /// <summary>The largest <c>wx + wy</c>: half the leapfrog limit (low dispersion, ample margin).</summary>
    public const float StabilityLimit = 0.5f;

    /// <summary>The most drops waiting (queued and rain); more are discarded.</summary>
    public const int MaxQueue = 2 * WaveField.MaxDropsPerUpdate;

    /// <summary>The strength of an absorbing band (see <see cref="Coefficients" />).</summary>
    public const float SpongeGain = 6f;

    /// <summary>The band width whose outermost damping a mask value of 1 (just below solid) gives shallows.</summary>
    public const float ShoreWidth = 12f;

    /// <summary>A Gaussian is left out beyond this many radii (exp(-16): nothing).</summary>
    public const float CutoffRadii = 4f;

    /// <summary>The step's numbers for <paramref name="options" /> (assumed checked).</summary>
    /// <param name="options">The options.</param>
    /// <returns>The coefficients.</returns>
    public static WaveCoefficients Coefficients(WaveFieldOptions options)
    {
        float dt = 1f / options.StepsPerSecond;
        Vector2 cell = CellSize(options);
        float wx = Square(options.WaveSpeed * dt / cell.X);
        float wy = Square(options.WaveSpeed * dt / cell.Y);
        float kept = MathF.Pow(Math.Clamp(options.Damping, 0f, 1f), 2f * dt);
        float level = 1f - (0.25f * Square(1f - MathF.Sqrt(kept)));
        float courant = options.WaveSpeed * dt / MathF.Min(cell.X, cell.Y);
        (uint edge, uint band) = options.Edge.Kind switch
        {
            WaveEdgeKind.Absorb => (1u, (uint)BandWidth(options.Edge.Width, options.Columns, options.Rows)),
            WaveEdgeKind.Wrap => (2u, 0u),
            _ => (0u, 0u),
        };
        float sponge = band > 0 ? MathF.Min(SpongeGain * courant / band, 0.5f) : 0f;
        float shore = MathF.Min(SpongeGain * courant / ShoreWidth, 0.5f);
        return new WaveCoefficients(dt, cell, wx, wy, kept, level, sponge, shore, edge, band);
    }

    private static float Square(float value) => value * value;

    /// <summary>An absorbing band's width kept between 1 and half the smaller side.</summary>
    /// <param name="width">The width asked for.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <returns>The width.</returns>
    public static int BandWidth(int width, int columns, int rows) => Math.Clamp(width, 1, Math.Max(Math.Min(columns, rows) / 2, 1));

    /// <summary>The size of one cell.</summary>
    /// <param name="options">The options.</param>
    /// <returns>The cell size.</returns>
    public static Vector2 CellSize(WaveFieldOptions options) => new Vector2(options.Size.X / options.Columns, options.Size.Y / options.Rows);

    /// <summary>Checks every option; the exception says what to change.</summary>
    /// <param name="options">The options.</param>
    /// <exception cref="ArgumentException">An option is out of range.</exception>
    public static void CheckOptions(WaveFieldOptions options)
    {
        int low = WaveField.MinGridSize;
        int high = WaveField.MaxGridSize;
        if (options.Columns < low || options.Columns > high || options.Rows < low || options.Rows > high)
        {
            throw new ArgumentException("A wave field has " + low + " to " + high + " cells on a side; WaveFieldOptions asks for " + options.Columns + " x " + options.Rows + ".", nameof(options));
        }

        Vector2 size = options.Size;
        if (!(size.X > 0f && size.Y > 0f && float.IsFinite(size.X) && float.IsFinite(size.Y)))
        {
            throw new ArgumentException("WaveFieldOptions.Size must be positive on both axes; it is " + Format(size) + ".", nameof(options));
        }

        if (!(options.StepsPerSecond >= 1f && options.StepsPerSecond <= 2000f))
        {
            throw new ArgumentException("WaveFieldOptions.StepsPerSecond must be 1 to 2000; it is " + Format(options.StepsPerSecond) + ".", nameof(options));
        }

        if (options.MaxStepsPerFrame < 1 || options.MaxStepsPerFrame > 64)
        {
            throw new ArgumentException("WaveFieldOptions.MaxStepsPerFrame must be 1 to 64; it is " + options.MaxStepsPerFrame + ".", nameof(options));
        }

        CheckDamping(options.Damping);
        CheckSpeed(options.WaveSpeed, options.StepsPerSecond, CellSize(options));
    }

    /// <summary>Checks a damping (0 to 1).</summary>
    /// <param name="damping">The damping.</param>
    /// <exception cref="ArgumentException">Outside 0 to 1.</exception>
    public static void CheckDamping(float damping)
    {
        if (!(damping >= 0f && damping <= 1f))
        {
            throw new ArgumentException("A wave field's damping is the fraction of a wave's height left after one second, 0 to 1 (1: none); it is " + Format(damping) + ".", nameof(damping));
        }
    }

    /// <summary>
    /// THE STABILITY RULE <c>wx + wy &lt;= 0.5</c>: the exception names the highest speed the rate allows and the lowest
    /// rate that holds the speed.
    /// </summary>
    /// <param name="speed">The wave speed.</param>
    /// <param name="stepsPerSecond">The rate.</param>
    /// <param name="cell">The cell size.</param>
    /// <exception cref="ArgumentException">The speed is negative, not finite or too fast for the rate.</exception>
    public static void CheckSpeed(float speed, float stepsPerSecond, Vector2 cell)
    {
        if (!(speed >= 0f && float.IsFinite(speed)))
        {
            throw new ArgumentException("A wave speed must be 0 or more units per second; it is " + Format(speed) + ".", nameof(speed));
        }

        float inverse = (1f / (cell.X * cell.X)) + (1f / (cell.Y * cell.Y));
        float dt = 1f / stepsPerSecond;
        if (speed * speed * dt * dt * inverse > StabilityLimit)
        {
            float fastest = stepsPerSecond * MathF.Sqrt(StabilityLimit / inverse);
            float lowest = MathF.Ceiling(speed * MathF.Sqrt(inverse / StabilityLimit));
            throw new ArgumentException(
                "A wave speed of " + Format(speed) + " units per second is too fast for " + Format(stepsPerSecond) + " steps per second on cells of " + Format(cell.X) + " x " + Format(cell.Y) + " units: at this rate waves may move at most "
                + fastest.ToString("F3", CultureInfo.InvariantCulture) + " units per second. Raise WaveFieldOptions.StepsPerSecond to at least " + Format(lowest) + ", lower the speed, or use larger cells.",
                nameof(speed));
        }
    }

    /// <summary>A number as the messages show it.</summary>
    /// <param name="value">The number.</param>
    /// <returns>The text.</returns>
    public static string Format(float value) => value.ToString(CultureInfo.InvariantCulture);

    private static string Format(Vector2 value) => "(" + Format(value.X) + ", " + Format(value.Y) + ")";

    /// <summary>
    /// THE FIXED RATE: the steps an update runs for <paramref name="accumulated" /> clock seconds (the carried time plus
    /// this frame's delta) - at most <paramref name="max" /> - and the seconds carried to the next update (less than one
    /// step; the whole steps beyond the cap are dropped).
    /// </summary>
    /// <param name="accumulated">The accumulated seconds.</param>
    /// <param name="stepsPerSecond">The rate.</param>
    /// <param name="max">The cap.</param>
    /// <returns>The steps and the carried seconds.</returns>
    public static (int Steps, double Carried) StepCount(double accumulated, float stepsPerSecond, int max)
    {
        double rate = stepsPerSecond;
        double whole = Math.Floor((Math.Max(accumulated, 0.0) * rate) + 1e-9);
        double rest = Math.Max(accumulated - (whole / rate), 0.0);
        return ((int)Math.Min(whole, max), rest);
    }

    /// <summary>The error function (Abramowitz and Stegun 7.1.26; error below 1.5e-7) - the shader's <c>erf_approx</c>.</summary>
    /// <param name="x">The argument.</param>
    /// <returns>erf(x).</returns>
    public static float Erf(float x)
    {
        float sign = x < 0f ? -1f : 1f;
        x = MathF.Abs(x);
        float t = 1f / (1f + (0.3275911f * x));
        float poly = t * (0.2548296f + (t * (-0.28449674f + (t * (1.4214137f + (t * (-1.453152f + (t * 1.0614054f))))))));
        return sign * (1f - (poly * MathF.Exp(-x * x)));
    }

    /// <summary>The offset from <paramref name="center" /> to <paramref name="point" />, through the nearest repeat of a wrapping field.</summary>
    /// <param name="point">The point.</param>
    /// <param name="center">The centre.</param>
    /// <param name="size">The field's size.</param>
    /// <param name="wrap">The field wraps.</param>
    /// <returns>The offset.</returns>
    public static Vector2 Offset(Vector2 point, Vector2 center, Vector2 size, bool wrap)
    {
        Vector2 d = point - center;
        if (!wrap) return d;
        Vector2 f = (d / size) + new Vector2(0.5f);
        return d - (new Vector2(MathF.Floor(f.X), MathF.Floor(f.Y)) * size);
    }

    /// <summary>A drop's Gaussian at offset <paramref name="d" />: <c>exp(-(|d| / radius)^2)</c> (0 beyond four radii).</summary>
    /// <param name="d">The offset.</param>
    /// <param name="radius">The radius.</param>
    /// <returns>The Gaussian.</returns>
    public static float Gaussian(Vector2 d, float radius)
    {
        float r2 = radius * radius;
        float d2 = d.LengthSquared();
        if (r2 <= 0f || d2 >= CutoffRadii * CutoffRadii * r2) return 0f;
        return MathF.Exp(-d2 / r2);
    }

    /// <summary>
    /// A wake's pressed path at <paramref name="p" /> for the stretch from <paramref name="a" /> to <paramref name="b" />:
    /// the Gaussian of <paramref name="radius" /> swept along the stretch and divided by its line integral, so a long
    /// straight path presses exactly 1 along its middle and consecutive stretches add up to the whole path.
    /// </summary>
    /// <param name="p">The point.</param>
    /// <param name="a">The stretch's start.</param>
    /// <param name="b">The stretch's end.</param>
    /// <param name="radius">The radius.</param>
    /// <returns>The profile.</returns>
    public static float PathProfile(Vector2 p, Vector2 a, Vector2 b, float radius)
    {
        float length = (b - a).Length();
        if (length < 1e-6f || radius <= 0f) return 0f;
        Vector2 along = (b - a) / length;
        Vector2 w = p - a;
        float t = Vector2.Dot(w, along);
        float d2 = MathF.Max(w.LengthSquared() - (t * t), 0f);
        float r2 = radius * radius;
        if (d2 >= CutoffRadii * CutoffRadii * r2) return 0f;
        return 0.5f * MathF.Exp(-d2 / r2) * (Erf((length - t) / radius) + Erf(t / radius));
    }

    /// <summary>The per-step damping of an absorbing band at cell (i, j): <c>sponge * ((band - d) / band)^2</c> for a cell d cells from the nearest edge, 0 beyond the band.</summary>
    /// <param name="i">The column.</param>
    /// <param name="j">The row.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <param name="c">The coefficients.</param>
    /// <returns>The damping.</returns>
    public static float SpongeAt(int i, int j, int columns, int rows, in WaveCoefficients c)
    {
        if (c.Band == 0) return 0f;
        int d = Math.Min(Math.Min(i, j), Math.Min(columns - 1 - i, rows - 1 - j));
        if (d >= c.Band) return 0f;
        float x = (c.Band - d) / (float)c.Band;
        return c.Sponge * x * x;
    }

    /// <summary>
    /// THE NEIGHBOUR RULE: the value of cell (i, j) as a neighbour of a cell whose value is <paramref name="center" /> -
    /// outside the grid: the cell itself (Reflect, Absorb) or the opposite edge (Wrap); a solid neighbour: the cell itself
    /// (so a mask reflects exactly like a wall).
    /// </summary>
    /// <param name="value">The values by index.</param>
    /// <param name="mask">The mask, or null.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <param name="wrap">The field wraps.</param>
    /// <param name="i">The column (may be outside).</param>
    /// <param name="j">The row (may be outside).</param>
    /// <param name="center">The asking cell's value.</param>
    /// <returns>The neighbour's value.</returns>
    public static float Neighbour(Func<int, float> value, float[] mask, int columns, int rows, bool wrap, int i, int j, float center)
    {
        if (wrap)
        {
            i = ((i % columns) + columns) % columns;
            j = ((j % rows) + rows) % rows;
        }
        else if (i < 0 || j < 0 || i >= columns || j >= rows)
        {
            return center;
        }

        int index = (j * columns) + i;
        if (mask != null && mask[index] >= Solid) return center;
        return value(index);
    }

    /// <summary>The next height of one cell (see the class remarks).</summary>
    /// <param name="h">Its height now.</param>
    /// <param name="p">Its height the step before.</param>
    /// <param name="left">The left neighbour.</param>
    /// <param name="right">The right neighbour.</param>
    /// <param name="up">The neighbour above (row - 1).</param>
    /// <param name="down">The neighbour below (row + 1).</param>
    /// <param name="maskValue">Its mask value.</param>
    /// <param name="sponge">Its band damping.</param>
    /// <param name="c">The coefficients.</param>
    /// <returns>The next height.</returns>
    public static float StepCell(float h, float p, float left, float right, float up, float down, float maskValue, float sponge, in WaveCoefficients c)
    {
        if (maskValue >= Solid) return 0f;
        float kept = c.Kept * (1f - (c.Shore * MathF.Max(maskValue, 0f))) * (1f - sponge);
        return (c.Level * h) + (kept * (h - p)) + (c.Wx * (left + right - (2f * h))) + (c.Wy * (up + down - (2f * h)));
    }

    /// <summary>One step of the whole grid: the next state OVERWRITES <paramref name="previous" /> (as on the GPU), <paramref name="current" /> is only read.</summary>
    /// <param name="current">The heights now.</param>
    /// <param name="previous">The heights the step before; receives the next.</param>
    /// <param name="mask">The mask, or null.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <param name="c">The coefficients.</param>
    public static void StepGrid(float[] current, float[] previous, float[] mask, int columns, int rows, in WaveCoefficients c)
    {
        bool wrap = c.Edge == 2;
        Func<int, float> value = index => current[index];
        for (int j = 0; j < rows; j++)
        {
            for (int i = 0; i < columns; i++)
            {
                int index = (j * columns) + i;
                float h = current[index];
                float left = Neighbour(value, mask, columns, rows, wrap, i - 1, j, h);
                float right = Neighbour(value, mask, columns, rows, wrap, i + 1, j, h);
                float up = Neighbour(value, mask, columns, rows, wrap, i, j - 1, h);
                float down = Neighbour(value, mask, columns, rows, wrap, i, j + 1, h);
                float m = mask != null ? mask[index] : 0f;
                previous[index] = StepCell(h, previous[index], left, right, up, down, m, SpongeAt(i, j, columns, rows, c), c);
            }
        }
    }

    /// <summary>
    /// THE PICTURE of the whole grid into <paramref name="output" />: per texel the height interpolated between the two
    /// states, central-difference slopes and the five-point Laplacian of the interpolated heights, by the neighbour rule;
    /// solid cells 0.
    /// </summary>
    /// <param name="current">The heights now.</param>
    /// <param name="previous">The heights the step before.</param>
    /// <param name="mask">The mask, or null.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <param name="c">The coefficients.</param>
    /// <param name="fraction">The interpolation fraction.</param>
    /// <param name="output">Receives the texels.</param>
    public static void PublishGrid(float[] current, float[] previous, float[] mask, int columns, int rows, in WaveCoefficients c, float fraction, Vector4[] output)
    {
        bool wrap = c.Edge == 2;
        Func<int, float> value = index => previous[index] + ((current[index] - previous[index]) * fraction);
        for (int j = 0; j < rows; j++)
        {
            for (int i = 0; i < columns; i++)
            {
                int index = (j * columns) + i;
                if (mask != null && mask[index] >= Solid)
                {
                    output[index] = Vector4.Zero;
                    continue;
                }

                float h = value(index);
                float left = Neighbour(value, mask, columns, rows, wrap, i - 1, j, h);
                float right = Neighbour(value, mask, columns, rows, wrap, i + 1, j, h);
                float up = Neighbour(value, mask, columns, rows, wrap, i, j - 1, h);
                float down = Neighbour(value, mask, columns, rows, wrap, i, j + 1, h);
                output[index] = Texel(h, left, right, up, down, c.Cell);
            }
        }
    }

    /// <summary>One texel of the picture: height, dh/dx, dh/dy, Laplacian.</summary>
    /// <param name="h">The height.</param>
    /// <param name="left">The left neighbour.</param>
    /// <param name="right">The right neighbour.</param>
    /// <param name="up">The neighbour above.</param>
    /// <param name="down">The neighbour below.</param>
    /// <param name="cell">The cell size.</param>
    /// <returns>The texel.</returns>
    public static Vector4 Texel(float h, float left, float right, float up, float down, Vector2 cell)
    {
        float dx = (right - left) / (2f * cell.X);
        float dy = (down - up) / (2f * cell.Y);
        float laplacian = ((left + right - (2f * h)) / (cell.X * cell.X)) + ((up + down - (2f * h)) / (cell.Y * cell.Y));
        return new Vector4(h, dx, dy, laplacian);
    }

    /// <summary>The height a disturbance adds at point <paramref name="p" /> (negative presses down): every drop and every wake stretch.</summary>
    /// <param name="p">The point.</param>
    /// <param name="size">The field's size.</param>
    /// <param name="wrap">The field wraps.</param>
    /// <param name="drops">The drops (x, y, radius, depth).</param>
    /// <param name="wakes">The wake stretches.</param>
    /// <returns>The height added.</returns>
    public static float DisturbanceAt(Vector2 p, Vector2 size, bool wrap, IReadOnlyList<Vector4> drops, IReadOnlyList<(Vector4 Ends, Vector4 Look)> wakes)
    {
        float add = 0f;
        foreach (Vector4 d in drops) add -= d.W * Gaussian(Offset(p, new Vector2(d.X, d.Y), size, wrap), d.Z);
        foreach ((Vector4 ends, Vector4 look) in wakes)
        {
            Vector2 a = new Vector2(ends.X, ends.Y);
            Vector2 b = new Vector2(ends.Z, ends.W);
            Vector2 shift = Offset(p, b, size, wrap) - (p - b);
            add -= look.Y * PathProfile(p + shift, a, b, look.X);
            add -= look.Z * Gaussian(Offset(p, b, size, wrap), look.X);
        }

        return add;
    }

    /// <summary>Adds the disturbances to BOTH states (pressed in at rest: no velocity of their own); solid cells are left alone.</summary>
    /// <param name="current">The heights now.</param>
    /// <param name="previous">The heights the step before.</param>
    /// <param name="mask">The mask, or null.</param>
    /// <param name="columns">The columns.</param>
    /// <param name="rows">The rows.</param>
    /// <param name="c">The coefficients.</param>
    /// <param name="size">The field's size.</param>
    /// <param name="drops">The drops.</param>
    /// <param name="wakes">The wake stretches.</param>
    public static void DisturbGrid(float[] current, float[] previous, float[] mask, int columns, int rows, in WaveCoefficients c, Vector2 size, IReadOnlyList<Vector4> drops, IReadOnlyList<(Vector4 Ends, Vector4 Look)> wakes)
    {
        bool wrap = c.Edge == 2;
        for (int j = 0; j < rows; j++)
        {
            for (int i = 0; i < columns; i++)
            {
                int index = (j * columns) + i;
                if (mask != null && mask[index] >= Solid) continue;
                Vector2 p = new Vector2((i + 0.5f) * c.Cell.X, (j + 0.5f) * c.Cell.Y);
                float add = DisturbanceAt(p, size, wrap, drops, wakes);
                current[index] += add;
                previous[index] += add;
            }
        }
    }

    /// <summary>The value of half-precision bits (the picture as read back from the GPU).</summary>
    /// <param name="bits">The bits.</param>
    /// <returns>The value.</returns>
    public static float HalfToSingle(ushort bits)
    {
        float sign = (bits & 0x8000) != 0 ? -1f : 1f;
        int exponent = (bits >> 10) & 0x1f;
        float mantissa = bits & 0x3ff;
        return exponent switch
        {
            0 => sign * mantissa * MathF.Pow(2f, -24f),
            31 => mantissa == 0f ? sign * float.PositiveInfinity : float.NaN,
            _ => sign * (1f + (mantissa / 1024f)) * MathF.Pow(2f, exponent - 15),
        };
    }
}
