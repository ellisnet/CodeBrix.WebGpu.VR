using System;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// How a Lottie animation plays as a FUNCTION OF THE SESSION TIME: which frames
/// (<see cref="Range"/>), how they repeat (<see cref="Playback"/>), how fast (<see cref="Speed"/>) and
/// from when (<see cref="BeginTime"/>, <see cref="StartOffset"/>). Nothing reads a clock: the frame
/// shown at session time t is a function of t alone. The playhead at t is
/// <c>(t - BeginTime) x Speed + StartOffset</c> seconds into the range (before <see cref="BeginTime"/>:
/// <see cref="StartOffset"/>), then looped, ping-ponged or held, and multiplied by the document's frame
/// rate. A held (or ping-ponged) last frame is shown just inside the range's end, because Lottie's out
/// point is exclusive. To seek one animation, give its shape new options from the session time you are
/// at (a new <see cref="BeginTime"/> or <see cref="StartOffset"/>).
/// </summary>
public sealed class LottiePlayOptions : IEquatable<LottiePlayOptions>
{
    //How far inside the range's end a held or ping-ponged last frame is shown
    internal const double LastFrameInset = 1e-6;

    private double _speed = 1d;
    private LottieRange _range = LottieRange.Whole;

    /// <summary>Loop (the default), ping-pong, or play once and hold the last frame.</summary>
    public LottiePlayback Playback { get; set; } = LottiePlayback.Loop;

    /// <summary>The playback rate; 1 by default. Negative plays backwards; 0 holds <see cref="StartOffset"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the value is not finite.</exception>
    public double Speed
    {
        get => _speed;
        set
        {
            if (!double.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _speed = value;
        }
    }

    /// <summary>The frames that play; the whole document by default (<c>null</c> sets it back).</summary>
    public LottieRange Range
    {
        get => _range;
        set => _range = value ?? LottieRange.Whole;
    }

    /// <summary>The session time, in seconds, at which playback begins; 0 by default. Before it the frame at <see cref="StartOffset"/> is shown.</summary>
    public double BeginTime { get; set; }

    /// <summary>Where in the range playback begins, in seconds of the animation's own time; 0 by default.</summary>
    public double StartOffset { get; set; }

    /// <summary>Shows whole frames only (the frame number rounded down), as a player without in-between frames does; <c>false</c> by default (every session time has its own in-between frame).</summary>
    public bool WholeFrames { get; set; }

    /// <summary>The defaults with another playback mode.</summary>
    /// <param name="playback">The playback mode.</param>
    /// <returns>New options.</returns>
    public static LottiePlayOptions Playing(LottiePlayback playback) => new LottiePlayOptions { Playback = playback };

    /// <summary>A copy of these options.</summary>
    /// <returns>The copy.</returns>
    public LottiePlayOptions Clone() => (LottiePlayOptions)MemberwiseClone();

    //The playhead, in seconds into the range, before the playback mode is applied
    private double Playhead(double time) => time < BeginTime ? StartOffset : ((time - BeginTime) * Speed) + StartOffset;

    //The Lottie frame shown at session time `time` for the frames start..end at frameRate frames per second
    internal double FrameIn(double start, double end, double frameRate, double time)
    {
        double frames = end - start;
        if (double.IsNaN(frames) || frames <= 0d || double.IsNaN(frameRate) || frameRate <= 0d || !double.IsFinite(time)) { return start; }
        double length = frames / frameRate;
        double local = Playhead(time);
        double seconds;
        switch (Playback)
        {
            case LottiePlayback.PingPong:
            {
                double period = 2d * length;
                double m = RemEuclid(local, period);
                seconds = m <= length ? m : period - m;
                break;
            }
            case LottiePlayback.Hold:
                seconds = Math.Clamp(local, 0d, length);
                break;
            default:
                seconds = RemEuclid(local, length);
                break;
        }
        double offset = seconds * frameRate;
        if (WholeFrames) { offset = Math.Floor(offset); }
        return Math.Max(Math.Min(start + offset, end - LastFrameInset), start);
    }

    //True when a Hold playback has reached the end of its range (its start, playing backwards)
    internal bool FinishedIn(double start, double end, double frameRate, double time)
    {
        if (Playback != LottiePlayback.Hold || time < BeginTime || double.IsNaN(frameRate) || frameRate <= 0d) { return false; }
        double length = Math.Max(end - start, 0d) / frameRate;
        double local = Playhead(time);
        if (Speed > 0d) { return local >= length; }
        if (Speed < 0d) { return local <= 0d; }
        return false;
    }

    //The session time at which the playhead first reaches a frame playing forwards from BeginTime;
    //  null when it never does in the first pass
    internal double? TimeOfFrame(double start, double end, double frameRate, double frame)
    {
        if (double.IsNaN(Speed) || Speed <= 0d || double.IsNaN(frameRate) || frameRate <= 0d || frame < start || frame >= end) { return null; }
        double seconds = ((frame - start) / frameRate) - StartOffset;
        if (seconds < 0d) { return null; }
        return BeginTime + (seconds / Speed);
    }

    private static double RemEuclid(double a, double b)
    {
        double r = a % b;
        return r < 0d ? r + Math.Abs(b) : r;
    }

    /// <summary>Whether other options are the same.</summary>
    /// <param name="other">The other options.</param>
    /// <returns><c>true</c> when equal.</returns>
    public bool Equals(LottiePlayOptions other) => other != null && Playback == other.Playback && Speed.Equals(other.Speed)
        && Range.Equals(other.Range) && BeginTime.Equals(other.BeginTime) && StartOffset.Equals(other.StartOffset) && WholeFrames == other.WholeFrames;

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as LottiePlayOptions);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Playback, Speed, Range, BeginTime, StartOffset, WholeFrames);
}
