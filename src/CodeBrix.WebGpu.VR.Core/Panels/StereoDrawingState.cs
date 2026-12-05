using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What a panel's drawing WITH DEPTH (<see cref="StereoDrawingOptions"/>) was last drawn with
/// (<c>Panel.StereoDrawingState</c>): the separation asked for and the one applied, which limits applied, and the largest
/// disparities in degrees.
/// </summary>
public sealed class StereoDrawingState
{
    internal StereoDrawingState(ulong frame, float requested, float applied, StereoLimits limited, float behindDegrees, float frontDegrees, float viewingDistance,
        float eyeSeparation, float metresPerUnit, float maximumDisparityDegrees)
    {
        Frame = frame;
        RequestedSeparation = requested;
        AppliedSeparation = applied;
        Limited = limited;
        BehindDegrees = behindDegrees;
        FrontDegrees = frontDegrees;
        ViewingDistance = viewingDistance;
        EyeSeparation = eyeSeparation;
        MetresPerUnit = metresPerUnit;
        MaximumDisparityDegrees = maximumDisparityDegrees;
    }

    /// <summary>The frame it was drawn in.</summary>
    public ulong Frame { get; }

    /// <summary>The separation asked for, drawing units (the default worked out when none was given).</summary>
    public float RequestedSeparation { get; }

    /// <summary>The separation drawn with, drawing units.</summary>
    public float AppliedSeparation { get; }

    /// <summary>Which limits scaled the separation down (<see cref="StereoLimits.None"/>: none).</summary>
    public StereoLimits Limited { get; }

    /// <summary>The largest disparity of any layer BEHIND the surface, degrees at the viewing distance.</summary>
    public float BehindDegrees { get; }

    /// <summary>The largest disparity of any layer IN FRONT of the surface, degrees at the viewing distance.</summary>
    public float FrontDegrees { get; }

    /// <summary>The viewing distance used, metres.</summary>
    public float ViewingDistance { get; }

    /// <summary>The eye separation used, metres.</summary>
    public float EyeSeparation { get; }

    /// <summary>A drawing unit's size on the panel, metres.</summary>
    public float MetresPerUnit { get; }

    /// <summary>The largest-disparity setting in force, degrees (0: none).</summary>
    public float MaximumDisparityDegrees { get; }
}

/// <summary>Which limits scaled a drawing-with-depth's separation down (<see cref="StereoDrawingState.Limited"/>).</summary>
[Flags]
public enum StereoLimits
{
    /// <summary>None: drawn as asked.</summary>
    None = 0,

    /// <summary>The largest-disparity setting (<see cref="StereoDrawingOptions.MaximumDisparityDegrees"/>).</summary>
    MaximumDisparity = 1,

    /// <summary>The eye separation behind the surface (always applies).</summary>
    EyeSeparation = 2,

    /// <summary>The panel's size was not known when it was drawn (not shown then): held to the default.</summary>
    PanelSizeUnknown = 4,
}
