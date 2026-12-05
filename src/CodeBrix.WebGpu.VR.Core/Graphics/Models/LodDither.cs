using System;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The dither (dot) pattern of a level-of-detail fade (source A's arithmetic, kept for <see cref="LodInstance.Select"/>'s
/// fade steps): the code a renderer's instance record carries for it, and which pixels a fading level keeps.
/// </summary>
/// <remarks>
/// THE PATTERN: an 8 x 8 ordered (Bayer) matrix gives every pixel a rank 0..63 from the low three bits of its x and y. A
/// fade at step k of <see cref="Steps" /> keeps, for the level coming IN, the pixels of rank below k and, for the level
/// going OUT, the pixels of rank k and above: the two sets are complementary for every k - every pixel is drawn by
/// exactly one of the two levels, so a cross-fade never leaves a hole and never covers a pixel twice. Integer arithmetic
/// only, so every shader variant (and this class) agrees on every pixel. The test is per PIXEL (the fragment's position),
/// so a discard drops the whole pixel at 1 and at 4 samples alike.
/// </remarks>
internal static class LodDither
{
    /// <summary>The steps of a fade: a fade's coverage moves in steps of 1/64 (one rank of the 8 x 8 matrix).</summary>
    public const uint Steps = 64;

    /// <summary>The code's flag of the level coming in (keeps ranks below the step).</summary>
    public const uint Incoming = 0x100;

    /// <summary>The code's flag of the level going out (keeps ranks from the step up).</summary>
    public const uint Outgoing = 0x200;

    /// <summary>
    /// The rank of pixel (x, y) in the 8 x 8 ordered-dither matrix, 0..63: the bits of <c>x ^ y</c> and of <c>y</c>
    /// interleaved, lowest bits first and most significant (the recursive Bayer matrix).
    /// </summary>
    /// <param name="x">The pixel's column.</param>
    /// <param name="y">The pixel's row.</param>
    /// <returns>The rank.</returns>
    public static uint Rank(uint x, uint y)
    {
        x &= 7;
        y &= 7;
        uint v = x ^ y;
        return ((v & 1) << 5) | ((y & 1) << 4) | ((v & 2) << 2) | ((y & 2) << 1) | ((v & 4) >> 1) | ((y & 4) >> 2);
    }

    /// <summary>
    /// The record code of a fading level at <paramref name="step" /> (0..64) of its fade: <paramref name="incoming" /> for
    /// the level that fades in (coverage step / 64), else the level that fades out (coverage 1 - step / 64). 0 (no dither)
    /// when that coverage is whole.
    /// </summary>
    /// <param name="incoming">True for the level coming in.</param>
    /// <param name="step">The step, clamped to 64.</param>
    /// <returns>The code.</returns>
    public static uint Code(bool incoming, uint step)
    {
        step = Math.Min(step, Steps);
        if (incoming) return step == Steps ? 0 : Incoming | step;
        return step == 0 ? 0 : Outgoing | step;
    }

    /// <summary>True when a draw with <paramref name="code" /> keeps pixel (x, y) (code 0: every pixel).</summary>
    /// <param name="x">The pixel's column.</param>
    /// <param name="y">The pixel's row.</param>
    /// <param name="code">The code.</param>
    /// <returns>True when kept.</returns>
    public static bool Keeps(uint x, uint y, uint code)
    {
        uint step = code & 0xFF;
        if ((code & Incoming) != 0) return Rank(x, y) < step;
        if ((code & Outgoing) != 0) return Rank(x, y) >= step;
        return true;
    }

    /// <summary>The share of pixels a draw with <paramref name="code" /> keeps - what a BLENDED part multiplies its alpha by instead of dithering (code 0: 1).</summary>
    /// <param name="code">The code.</param>
    /// <returns>The coverage, 0 to 1.</returns>
    public static float Coverage(uint code)
    {
        float step = Math.Min(code & 0xFF, Steps) / (float)Steps;
        if ((code & Incoming) != 0) return step;
        if ((code & Outgoing) != 0) return 1f - step;
        return 1f;
    }
}
