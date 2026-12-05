namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Where a motion controller is in its life.
/// </summary>
public enum HandStatus
{
    /// <summary>No controller for this hand.</summary>
    Absent = 0,

    /// <summary>Connected; reading its calibration (no pose yet).</summary>
    Calibrating = 1,

    /// <summary>
    /// Connected but not aligned yet: shown hovering in front of the wearer (its pose is that parking place) until
    /// a short tap of its MENU button aligns it (the menu button alignment rule). The library draws it and the
    /// activation prompts; the application should not use it for pointing or picking up.
    /// </summary>
    Parked = 2,

    /// <summary>Following the physical controller.</summary>
    Ready = 3,
}
