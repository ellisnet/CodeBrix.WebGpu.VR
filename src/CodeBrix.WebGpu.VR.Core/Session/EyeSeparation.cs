using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The eye separation used for the stereo views (the distance between the viewer's eyes, not where the lenses
/// are).
/// </summary>
public readonly struct EyeSeparation
{
    private EyeSeparation(EyeSeparationMode mode, float millimetres)
    {
        Mode = mode;
        Millimetres = millimetres;
    }

    /// <summary>Follow the headset's lens separation (its IPD dial); the calibration's until the dial reports.</summary>
    public static EyeSeparation FollowLenses => new EyeSeparation(EyeSeparationMode.FollowLenses, 0f);

    /// <summary>The factory calibration's eye separation.</summary>
    public static EyeSeparation Calibration => new EyeSeparation(EyeSeparationMode.Calibration, 0f);

    /// <summary>How it is chosen.</summary>
    public EyeSeparationMode Mode { get; }

    /// <summary>The fixed separation, millimetres (0 otherwise).</summary>
    public float Millimetres { get; }

    /// <summary>A fixed separation of 50 to 80 mm.</summary>
    /// <param name="millimetres">The separation.</param>
    /// <returns>The eye separation.</returns>
    public static EyeSeparation Fixed(float millimetres)
    {
        if (!(millimetres >= 50f && millimetres <= 80f))
        {
            throw new ArgumentOutOfRangeException(nameof(millimetres), "The eye separation must be 50 to 80 mm.");
        }

        return new EyeSeparation(EyeSeparationMode.Fixed, millimetres);
    }
}
