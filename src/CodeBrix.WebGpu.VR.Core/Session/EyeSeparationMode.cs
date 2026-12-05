namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How the <see cref="EyeSeparation"/> is chosen.
/// </summary>
public enum EyeSeparationMode
{
    /// <summary>Follow the lenses' dial.</summary>
    FollowLenses = 0,

    /// <summary>The calibration's.</summary>
    Calibration = 1,

    /// <summary>A fixed value.</summary>
    Fixed = 2,
}
