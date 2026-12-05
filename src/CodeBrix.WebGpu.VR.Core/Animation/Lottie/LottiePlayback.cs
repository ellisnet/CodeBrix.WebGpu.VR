namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>What a playing Lottie animation does at the end of its range.</summary>
public enum LottiePlayback
{
    /// <summary>Starts the range again from its first frame, for ever (the default).</summary>
    Loop = 0,

    /// <summary>Plays the range forwards, then backwards, then forwards again.</summary>
    PingPong = 1,

    /// <summary>Plays the range once and holds its last frame.</summary>
    Hold = 2,
}
