using System;

namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// The reference renderer's ON-SCREEN noise, transcribed from its shader (noise.wgsl: noise_hash,
/// noise_fade, noise_corner, noise_once, caustics_once; paint.wgsl: noise_value) in 32-bit
/// unsigned integer and single-precision float arithmetic. It is a DIFFERENT pattern from
/// <see cref="DrawingNoise"/> (which hashes with 64-bit integers in double precision) with the
/// same character and parameters - what the <c>NoiseShape</c> element draws, so a scene shows the same noise as the reference renderer does. The caustics kind is
/// the same pattern as <see cref="DrawingNoise.Caustics(double, double, double, long)"/>.
/// Everything is +, -, *, /, floor, sqrt, integer work and (for the 2D gradient corners and the
/// caustics) MathF.Sin and MathF.Cos - the same bits in both packages on one machine.
/// </summary>
internal static class ShaderNoise
{
    //noise.wgsl noise_hash: the lattice hash of a seed and three integer coordinates
    internal static uint Hash(uint seed, int x, int y, int z)
    {
        unchecked
        {
            uint h = seed ^ 0x9E3779B9u;
            h = (h ^ (uint)x) * 0x85EBCA6Bu;
            h = (h ^ (h >> 13) ^ (uint)y) * 0xC2B2AE35u;
            h = (h ^ (h >> 16) ^ (uint)z) * 0x27D4EB2Fu;
            h ^= h >> 15;
            h *= 0x2C1B3C6Du;
            return h ^ (h >> 12);
        }
    }

    private static float Fade(float t) => t * t * t * ((t * ((t * 6f) - 15f)) + 10f);

    //WGSL mix: e1 * (1 - e3) + e2 * e3
    private static float Mix(float a, float b, float t) => (a * (1f - t)) + (b * t);

    private static float Clamp(float v, float lo, float hi) => v < lo ? lo : (v > hi ? hi : v);

    //noise.wgsl noise_corner: a value in -1..1, or a gradient dotted with the offset
    private static float Corner(uint seed, int cx, int cy, int cz, float dx, float dy, float dz, bool gradient, bool three)
    {
        uint h = Hash(seed, cx, cy, cz);
        if (!gradient) { return ((h & 0xFFFFu) / 32767.5f) - 1f; }
        if (!three)
        {
            float a = (h & 7u) * 0.78539816f;
            return ((MathF.Cos(a) * dx) + (MathF.Sin(a) * dy)) * 1.41421356f;
        }
        uint g = h % 12u;
        float u = g < 8u ? dx : dy;
        float v = g < 4u ? dy : (g == 12u || g == 14u ? dx : dz);
        return ((g & 1u) == 0u ? u : -u) + ((g & 2u) == 0u ? v : -v);
    }

    //noise.wgsl noise_once: one octave of value or gradient noise, clamped to -1..1
    internal static float Once(uint seed, float qx, float qy, float qz, bool gradient, bool three)
    {
        float flx = MathF.Floor(qx), fly = MathF.Floor(qy), flz = MathF.Floor(qz);
        int ix = (int)flx, iy = (int)fly, iz = (int)flz;
        float fx = qx - flx, fy = qy - fly, fz = qz - flz;
        float ux = Fade(fx), uy = Fade(fy), uz = Fade(fz);
        float c0 = Corner(seed, ix, iy, iz, fx, fy, fz, gradient, three);
        float c1 = Corner(seed, unchecked(ix + 1), iy, iz, fx - 1f, fy, fz, gradient, three);
        float c2 = Corner(seed, ix, unchecked(iy + 1), iz, fx, fy - 1f, fz, gradient, three);
        float c3 = Corner(seed, unchecked(ix + 1), unchecked(iy + 1), iz, fx - 1f, fy - 1f, fz, gradient, three);
        float x00 = Mix(c0, c1, ux);
        float x10 = Mix(c2, c3, ux);
        float y0 = Mix(x00, x10, uy);
        if (!three) { return Clamp(y0, -1f, 1f); }
        int iz1 = unchecked(iz + 1);
        float c4 = Corner(seed, ix, iy, iz1, fx, fy, fz - 1f, gradient, three);
        float c5 = Corner(seed, unchecked(ix + 1), iy, iz1, fx - 1f, fy, fz - 1f, gradient, three);
        float c6 = Corner(seed, ix, unchecked(iy + 1), iz1, fx, fy - 1f, fz - 1f, gradient, three);
        float c7 = Corner(seed, unchecked(ix + 1), unchecked(iy + 1), iz1, fx - 1f, fy - 1f, fz - 1f, gradient, three);
        float x01 = Mix(c4, c5, ux);
        float x11 = Mix(c6, c7, ux);
        float y1 = Mix(x01, x11, uy);
        return Clamp(Mix(y0, y1, uz), -1f, 1f);
    }

    //---- the caustics kind (planes/drawing_caustics.rs, noise.wgsl caustics_once) ----

    internal const float WarpAmount = 0.3f;
    internal const float OrbitRadius = 0.15f;
    internal const float LineWidth = 0.22f;

    //A cell's point at a time, as an offset from the cell's corner (0.2 to 0.8 on each axis)
    internal static void CellPoint(uint seed, int cellX, int cellY, float z, out float px, out float py)
    {
        uint h = Hash(seed, cellX, cellY, 0);
        float restX = 0.35f + (0.3f * (h & 255u) / 255f);
        float restY = 0.35f + (0.3f * ((h >> 8) & 255u) / 255f);
        float start = ((h >> 16) & 1023u) / 1024f * MathF.Tau;
        float rate = 0.5f + (((h >> 26) & 31u) / 31f);
        float turn = (h >> 31) != 0u ? -rate : rate;
        float angle = start + (turn * z);
        px = restX + (OrbitRadius * MathF.Cos(angle));
        py = restY + (OrbitRadius * MathF.Sin(angle));
    }

    //The distances to the nearest and second-nearest cell point of the warped position,
    //  searching `reach` cells around (the pattern uses 1)
    internal static void NearestTwo(uint seed, float x, float y, float z, int reach, out float f1, out float f2)
    {
        float wx = x + (WarpAmount * MathF.Sin((0.73f * y) + (0.61f * z)));
        float wy = y + (WarpAmount * MathF.Sin((0.67f * x) - (0.53f * z)));
        float ix = MathF.Floor(wx), iy = MathF.Floor(wy);
        float fx = wx - ix, fy = wy - iy;
        int cx = (int)ix, cy = (int)iy;
        f1 = 1.0e9f;
        f2 = 1.0e9f;
        for (int dy = -reach; dy <= reach; dy++)
        {
            for (int dx = -reach; dx <= reach; dx++)
            {
                CellPoint(seed, unchecked(cx + dx), unchecked(cy + dy), z, out float px, out float py);
                float ox = dx + px - fx;
                float oy = dy + py - fy;
                float d = MathF.Sqrt((ox * ox) + (oy * oy));
                if (d < f1)
                {
                    f2 = f1;
                    f1 = d;
                }
                else if (d < f2)
                {
                    f2 = d;
                }
            }
        }
    }

    //One octave of the caustics pattern, in -1..1
    internal static float Caustics(uint seed, float x, float y, float z)
    {
        NearestTwo(seed, x, y, z, 1, out float f1, out float f2);
        float t = Clamp((f2 - f1) / LineWidth, 0f, 1f);
        float line = 1f - (t * t * (3f - (2f * t)));
        return (2f * line * line) - 1f;
    }

    //paint.wgsl noise_value: the fractal sum at a point of the shape's own space, -1..1. `seed`
    //  is the 32-bit seed (FoldSeed), `three` true when a z is given
    internal static float Value(DrawingNoiseKind kind, uint seed, float localX, float localY, float frequency, bool three, float z,
        int octaves, float lacunarity, float gain, float offsetX, float offsetY)
    {
        bool gradient = kind == DrawingNoiseKind.Gradient;
        bool caustics = kind == DrawingNoiseKind.Caustics;
        float qx = (localX + offsetX) * frequency;
        float qy = (localY + offsetY) * frequency;
        float qz = three ? z : 0f;
        float total = 0f, norm = 0f, amplitude = 1f, scale = 1f;
        int count = octaves < 1 ? 1 : octaves;
        for (int o = 0; o < count; o++)
        {
            float ox = qx * scale, oy = qy * scale, oz = qz * (three ? scale : 0f);
            uint s = unchecked(seed + (uint)o);
            float v = caustics ? Caustics(s, ox, oy, oz) : Once(s, ox, oy, oz, gradient, three);
            total += amplitude * v;
            norm += amplitude;
            amplitude *= gain;
            scale *= lacunarity;
        }
        if (norm == 0f) { return 0f; }
        return Clamp(total / norm, -1f, 1f);
    }

    //The 64-bit seed folded to the 32 bits the shader hashes with; the caustics kind takes the low
    //  32 bits instead, as its plane twin does
    internal static uint FoldSeed(DrawingNoiseKind kind, long seed)
        => kind == DrawingNoiseKind.Caustics
            ? unchecked((uint)seed)
            : unchecked((uint)((ulong)seed ^ ((ulong)seed >> 32)));
}
