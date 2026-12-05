namespace CodeBrix.WebGpu.VR.Animation.Planes;

/// <summary>
/// How the soft band of a wipe or an iris (<see cref="DrawingTransition"/>) ramps from the incoming
/// frame to the outgoing one.
/// </summary>
public enum DrawingWipeProfile
{
    /// <summary>A straight ramp across the band (the four-direction wipes' original edge).</summary>
    Linear = 0,

    /// <summary>A smoothstep ramp, <c>w * w * (3 - 2 * w)</c> of the straight one: no visible start or end of the band.</summary>
    Smooth = 1,
}
