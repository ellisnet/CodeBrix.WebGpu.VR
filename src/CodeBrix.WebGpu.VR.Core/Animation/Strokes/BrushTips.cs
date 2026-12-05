using System;
using System.Collections.Generic;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>
/// The brush tips of a stroke shape: up to <see cref="MaxTips"/> tips, all resampled to ONE size
/// (bilinear, pixel-centre grid) and given a mip chain down to 1 x 1 (each level
/// box-downsampled by 2 from the one before), made once when the tips are
/// made and stored as 8-bit (coverage, height) pairs (the planes' byte rule). A record's
/// <see cref="BrushStrokeRecord.Tip"/> is a 1-based index into the list given (0 = no picture). The
/// stroke rasteriser samples a tip trilinearly (bilinear within a level, clamped to the edge,
/// linear between the two levels the stroke's on-screen size selects). Immutable; compared by
/// identity.
/// </summary>
public sealed class BrushTips
{
    /// <summary>The most tips one set of tips holds (a record's tip index is 1..255; 0 = none).</summary>
    public const int MaxTips = 255;

    /// <summary>The largest side of a tip, texels.</summary>
    public const int MaxSize = 2048;

    //Per level: (width, height, bytes) - tips x height x width texels of two bytes (coverage, height)
    private readonly int[] _levelWidths;
    private readonly int[] _levelHeights;
    private readonly byte[][] _levels;

    /// <summary>Tips resampled to a size with their mip chains.</summary>
    /// <param name="width">The tips' width (along the stroke), a power of two, 1 to <see cref="MaxSize"/>.</param>
    /// <param name="height">The tips' height (across the stroke), a power of two, 1 to <see cref="MaxSize"/>.</param>
    /// <param name="tips">The tips, 1 to <see cref="MaxTips"/>.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="tips"/> or one of them is null.</exception>
    /// <exception cref="ArgumentException">Thrown when a side is not a power of two of 1 to 2048, or there are no tips or more than 255 (the message says what to do).</exception>
    public BrushTips(int width, int height, IReadOnlyList<BrushTip> tips)
    {
        if (tips == null) { throw new ArgumentNullException(nameof(tips)); }
        if (!IsPowerOfTwo(width) || !IsPowerOfTwo(height) || width > MaxSize || height > MaxSize)
        {
            throw new ArgumentException($"The brush tips' size {width} x {height} must be a power of two on each side, 1 to {MaxSize} (for example 64 x 32).");
        }
        if (tips.Count == 0 || tips.Count > MaxTips)
        {
            throw new ArgumentException($"Give 1 to {MaxTips} brush tips ({tips.Count} were given).", nameof(tips));
        }
        var coverage = new TipPlane[tips.Count];
        var thickness = new TipPlane[tips.Count];
        for (int i = 0; i < tips.Count; i++)
        {
            BrushTip tip = tips[i] ?? throw new ArgumentNullException(nameof(tips), $"Brush tip {i} is null.");
            coverage[i] = new TipPlane(tip.Size.Width, tip.Size.Height, tip.Coverage).Resized(width, height);
            thickness[i] = tip.Height == null ? null : new TipPlane(tip.Size.Width, tip.Size.Height, tip.Height).Resized(width, height);
        }
        int count = 1 + Math.Max(Log2(width), Log2(height));
        _levelWidths = new int[count];
        _levelHeights = new int[count];
        _levels = new byte[count][];
        for (int level = 0; level < count; level++)
        {
            int lw = Math.Max(width >> level, 1), lh = Math.Max(height >> level, 1);
            var bytes = new byte[tips.Count * lw * lh * 2];
            int o = 0;
            for (int i = 0; i < tips.Count; i++)
            {
                if (level > 0)
                {
                    coverage[i] = coverage[i].Downsampled(2);
                    if (thickness[i] != null) { thickness[i] = thickness[i].Downsampled(2); }
                }
                float[] c = coverage[i].Data;
                float[] t = thickness[i]?.Data;
                for (int k = 0; k < c.Length; k++)
                {
                    bytes[o++] = PlaneKernels.UnitToByte(c[k]);
                    bytes[o++] = t == null ? (byte)255 : PlaneKernels.UnitToByte(t[k]);
                }
            }
            _levelWidths[level] = lw;
            _levelHeights[level] = lh;
            _levels[level] = bytes;
        }
        Size = new Size(width, height);
        Count = tips.Count;
    }

    //A process-wide identity: the handle by which the contents cross to the native library once (CBDS RSRC)
    internal long Id { get; } = System.Threading.Interlocked.Increment(ref s_lastId);

    private static long s_lastId;

    /// <summary>The size every tip was resampled to (level 0).</summary>
    public Size Size { get; }

    /// <summary>The number of tips.</summary>
    public int Count { get; }

    /// <summary>The number of mip levels (level 0 at the size, down to 1 x 1).</summary>
    public int MipLevels => _levels.Length;

    /// <summary>One tip's texels at a mip level: (coverage, height) byte pairs, row by row (a copy).</summary>
    /// <param name="tip">The tip, 0-based (a record's tip index minus 1).</param>
    /// <param name="level">The mip level.</param>
    /// <returns>The texels.</returns>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the tip or the level is out of range.</exception>
    public byte[] GetTexels(int tip, int level)
    {
        if (level < 0 || level >= _levels.Length) { throw new ArgumentOutOfRangeException(nameof(level)); }
        if (tip < 0 || tip >= Count) { throw new ArgumentOutOfRangeException(nameof(tip)); }
        int n = _levelWidths[level] * _levelHeights[level] * 2;
        var result = new byte[n];
        Buffer.BlockCopy(_levels[level], tip * n, result, 0, n);
        return result;
    }

    //The bytes of every level (what an upload would send)
    internal int ByteCount
    {
        get
        {
            int total = 0;
            foreach (byte[] level in _levels) { total += level.Length; }
            return total;
        }
    }

    internal int LevelWidth(int level) => _levelWidths[level];

    internal int LevelHeight(int level) => _levelHeights[level];

    internal byte[] LevelBytes(int level) => _levels[level];

    private static bool IsPowerOfTwo(int v) => v > 0 && (v & (v - 1)) == 0;

    private static int Log2(int v)
    {
        int n = 0;
        while ((1 << (n + 1)) <= v) { n++; }
        return n;
    }

    /// <summary>
    /// Releases at once the copy of the tips the native library holds (uploaded once, the first time a drawing or a render
    /// named it; drawings already made keep their own). The object stays usable: naming it again uploads it again.
    /// (The contract mirrors a type that is not disposable, so this is an explicit member; without it the copy is
    /// released when the object is collected.)
    /// </summary>
    public void ReleaseNativeResources() => Native.DrawingNative.Current.Release(this);
}
