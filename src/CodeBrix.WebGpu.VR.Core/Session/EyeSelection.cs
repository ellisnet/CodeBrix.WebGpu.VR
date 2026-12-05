namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Which eye image(s) <see cref="VrSession.CaptureEyes"/> copies.
/// </summary>
public enum EyeSelection
{
    /// <summary>The left eye.</summary>
    Left = 0,

    /// <summary>The right eye.</summary>
    Right = 1,

    /// <summary>Both, side by side (left eye left).</summary>
    SideBySide = 2,
}
