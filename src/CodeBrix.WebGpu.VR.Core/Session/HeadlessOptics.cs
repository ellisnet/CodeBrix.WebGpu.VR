namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The optics a headless session draws with.
/// </summary>
public enum HeadlessOptics
{
    /// <summary>
    /// The profile's calibration: inline in the profile, or (for a model that supplies its own) a stored
    /// calibration of one such headset in the per-user captures folder (<c>PROFILE-ID-calibration.json</c>).
    /// </summary>
    Profile = 0,

    /// <summary>Made-up optics (both eyes level, 64 mm apart, about 100 degrees): for tests on any machine.</summary>
    Synthetic = 1,
}
