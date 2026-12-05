using System.Numerics;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// What native thumbstick locomotion did in one frame (part of <see cref="FrameInput"/>).
/// </summary>
public readonly struct LocomotionStep
{
    /// <summary>
    /// Creates a step.
    /// </summary>
    /// <param name="moved">How far the head moved through the world (horizontal metres).</param>
    /// <param name="turned">The snap turn made, radians (0: none).</param>
    /// <param name="speedFraction">The stick speed asked for, 0 to 1.</param>
    public LocomotionStep(Vector3 moved, float turned, float speedFraction)
    {
        Moved = moved;
        Turned = turned;
        SpeedFraction = speedFraction;
    }

    /// <summary>How far the head moved through the world this frame (horizontal metres).</summary>
    public Vector3 Moved { get; }

    /// <summary>The snap turn made this frame, radians (positive left; 0: none).</summary>
    public float Turned { get; }

    /// <summary>The stick speed asked for, 0 to 1 (for example for footstep sounds).</summary>
    public float SpeedFraction { get; }
}
