using System;
using CodeBrix.Imaging;
using CodeBrix.Imaging.Formats.Gif;
using CodeBrix.Imaging.Formats.Jxl;
using CodeBrix.Imaging.PixelFormats;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// An animated image in the native scene (an animated GIF or JPEG XL, or any multi-frame CodeBrix.Imaging image, or a list
/// of frames) with per-frame durations. Every frame is uploaded once; the frame shown follows the native scene time
/// (<see cref="GetFrameIndex" /> says which frame that is after a given playback time). Draw it with a
/// <see cref="SpriteBatch" /> into a panel, or use it as a texture.
/// </summary>
/// <remarks>
/// Timing: GIF frame delays are read from the file (a delay of 0 or 1 hundredths of a second plays as 100 ms, as web
/// browsers do), and so are JPEG XL frame durations (ticks at the file's ticks-per-second rate; a zero duration plays as
/// <see cref="AnimatedTextureOptions.DefaultFrameDuration" />); sources without timing use
/// <see cref="AnimatedTextureOptions.DefaultFrameDuration" />, and <see cref="AnimatedTextureOptions.FrameDurations" />
/// overrides both.
/// </remarks>
public sealed partial class AnimatedTexture
{
    private long[] frameEnds = { 1 };
    private TimeSpan[] durations = { TimeSpan.FromTicks(1) };
    private AnimationLoopMode loopMode;

    /// <summary>The number of frames.</summary>
    public int FrameCount { get; private set; } = 1;

    /// <summary>The width in pixels.</summary>
    public int Width { get; private set; }

    /// <summary>The height in pixels.</summary>
    public int Height { get; private set; }

    /// <summary>How playback continues after the last frame (may be changed at any time; a command).</summary>
    public AnimationLoopMode LoopMode
    {
        get => loopMode;
        set
        {
            loopMode = value;
            OnLoopModeChanged();
        }
    }

    /// <summary>The duration of one forward pass through every frame.</summary>
    public TimeSpan TotalDuration { get; private set; }

    /// <summary>The duration of one frame.</summary>
    /// <param name="frame">The frame index.</param>
    /// <returns>The duration.</returns>
    public TimeSpan GetFrameDuration(int frame)
    {
        if ((uint)frame >= (uint)FrameCount) throw new ArgumentOutOfRangeException(nameof(frame));
        return durations[frame];
    }

    /// <summary>The frame shown after <paramref name="elapsed" /> of playback (looping, ping-pong or once per <see cref="LoopMode" />).</summary>
    /// <param name="elapsed">The playback time (negative counts as zero).</param>
    /// <returns>The frame index.</returns>
    public int GetFrameIndex(TimeSpan elapsed)
    {
        long total = frameEnds[^1];
        int last = FrameCount - 1;
        if (last == 0 || total <= 0) return 0;
        long time = Math.Max(0, elapsed.Ticks);
        switch (LoopMode)
        {
            case AnimationLoopMode.Once:
                return time >= total ? last : Find(time);
            case AnimationLoopMode.PingPong:
                long back = total - durations[0].Ticks - durations[last].Ticks;
                if (back <= 0) return Find(time % total);
                long position = time % (total + back);
                if (position < total) return Find(position);
                return Find(frameEnds[last - 1] - 1 - (position - total));
            default:
                return Find(time % total);
        }
    }

    /// <summary>
    /// Sets the size, the frames' durations and the loop mode (called once by the constructor, before the native texture
    /// is made; it sends nothing).
    /// </summary>
    /// <param name="width">The width in pixels.</param>
    /// <param name="height">The height in pixels.</param>
    /// <param name="frameDurations">One positive duration per frame (at least one frame).</param>
    /// <param name="mode">The loop mode.</param>
    /// <exception cref="ArgumentException">No frames, or a duration that is not positive.</exception>
    internal void InitializeFrames(int width, int height, TimeSpan[] frameDurations, AnimationLoopMode mode)
    {
        ArgumentNullException.ThrowIfNull(frameDurations);
        if (frameDurations.Length == 0) throw new ArgumentException("An animated texture needs at least one frame.", nameof(frameDurations));
        long[] ends = new long[frameDurations.Length];
        long total = 0;
        for (int index = 0; index < frameDurations.Length; index++)
        {
            if (frameDurations[index] <= TimeSpan.Zero) throw new ArgumentException("Frame " + index + "'s duration is not positive.", nameof(frameDurations));
            total += frameDurations[index].Ticks;
            ends[index] = total;
        }

        Width = width;
        Height = height;
        FrameCount = frameDurations.Length;
        durations = (TimeSpan[])frameDurations.Clone();
        frameEnds = ends;
        TotalDuration = TimeSpan.FromTicks(total);
        loopMode = mode;
    }

    /// <summary>
    /// Reads the per-frame durations of a decoded image: the one place format-specific timing is read (GIF delays, JPEG XL
    /// tick durations); options override, sources without timing use the default duration.
    /// </summary>
    /// <param name="image">The decoded image.</param>
    /// <param name="options">The options.</param>
    /// <returns>One duration per frame (all positive).</returns>
    internal static TimeSpan[] ReadDurations(Image<Rgba32> image, AnimatedTextureOptions options)
    {
        int count = image.Frames.Count;
        TimeSpan[] result = new TimeSpan[count];
        bool gif = image.Format is GifFormat;
        bool jxl = image.Format is JxlFormat;
        double jxlTicksToSeconds = 0;
        if (jxl)
        {
            JxlMetadata metadata = image.Metadata.GetJxlMetadata();
            if (metadata.TicksPerSecondNumerator != 0) jxlTicksToSeconds = (double)metadata.TicksPerSecondDenominator / metadata.TicksPerSecondNumerator;
        }

        TimeSpan fallback = options.DefaultFrameDuration > TimeSpan.Zero ? options.DefaultFrameDuration : TimeSpan.FromMilliseconds(100);
        for (int index = 0; index < count; index++)
        {
            TimeSpan duration = fallback;
            if (options.FrameDurations != null && options.FrameDurations.Length > 0)
            {
                duration = options.FrameDurations[Math.Min(index, options.FrameDurations.Length - 1)];
            }
            else if (gif)
            {
                int delay = image.Frames[index].Metadata.GetGifMetadata().FrameDelay;
                duration = delay <= 1 ? TimeSpan.FromMilliseconds(100) : TimeSpan.FromMilliseconds(delay * 10.0);
            }
            else if (jxl && count > 1 && jxlTicksToSeconds > 0)
            {
                uint ticks = image.Frames[index].Metadata.GetJxlMetadata().Duration;
                if (ticks > 0) duration = TimeSpan.FromTicks((long)Math.Round(ticks * jxlTicksToSeconds * TimeSpan.TicksPerSecond));
            }

            result[index] = duration > TimeSpan.Zero ? duration : fallback;
        }

        return result;
    }

    private int Find(long time)
    {
        int low = 0;
        int high = frameEnds.Length - 1;
        while (low < high)
        {
            int middle = (low + high) >> 1;
            if (frameEnds[middle] > time) high = middle;
            else low = middle + 1;
        }

        return low;
    }

    /// <summary>Called when <see cref="LoopMode" /> changes: sends it.</summary>
    partial void OnLoopModeChanged();
}
