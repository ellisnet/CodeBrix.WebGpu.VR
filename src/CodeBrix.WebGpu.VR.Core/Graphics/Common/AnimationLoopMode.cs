namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How an animation clip (or an animated texture) continues after its last frame. The numeric values cross
/// the native interface (0 loop, 1 ping-pong, 2 once).</summary>
public enum AnimationLoopMode
{
    /// <summary>Start again from the first frame (forever).</summary>
    Loop,

    /// <summary>Play forwards, then backwards, then forwards again (the end frames are not repeated).</summary>
    PingPong,

    /// <summary>Play once and hold the last frame.</summary>
    Once,
}
