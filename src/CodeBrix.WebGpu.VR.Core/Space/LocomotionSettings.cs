using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The settings of native thumbstick locomotion (the runtime's <c>LocomotionSettings</c>).
/// </summary>
public readonly struct LocomotionSettings
{
    /// <summary>
    /// Creates settings.
    /// </summary>
    /// <param name="speed">Walking speed at full stick, metres per second (0 to 10).</param>
    /// <param name="snapAngle">The angle of one snap turn, radians.</param>
    /// <param name="snapDeadTime">The shortest time between two snap turns, seconds.</param>
    /// <param name="snapRepeat">A held turn stick snaps again after this long, seconds.</param>
    /// <param name="deadzone">Stick deflection ignored around the centre (0 to 1).</param>
    /// <param name="snapThreshold">Turn-stick deflection that snaps (0 to 1).</param>
    /// <param name="snapRearm">The turn stick must come back within this deflection before the next snap.</param>
    public LocomotionSettings(float speed, float snapAngle, float snapDeadTime, float snapRepeat, float deadzone, float snapThreshold, float snapRearm)
    {
        Speed = speed;
        SnapAngle = snapAngle;
        SnapDeadTime = snapDeadTime;
        SnapRepeat = snapRepeat;
        Deadzone = deadzone;
        SnapThreshold = snapThreshold;
        SnapRearm = snapRearm;
    }

    /// <summary>
    /// The runtime's defaults: walking pace (1.4 m/s), 30 degree snap turns with 0.25 s dead time, repeat after
    /// 0.6 s, dead zone 0.15, snap at 0.7, re-arm below 0.35.
    /// </summary>
    public static LocomotionSettings Default => new LocomotionSettings(1.4f, 30f * MathF.PI / 180f, 0.25f, 0.6f, 0.15f, 0.7f, 0.35f);

    /// <summary>Walking speed at full stick, metres per second.</summary>
    public float Speed { get; }

    /// <summary>The angle of one snap turn, radians.</summary>
    public float SnapAngle { get; }

    /// <summary>The shortest time between two snap turns, seconds.</summary>
    public float SnapDeadTime { get; }

    /// <summary>A held turn stick snaps again after this long, seconds.</summary>
    public float SnapRepeat { get; }

    /// <summary>Stick deflection ignored around the centre (0 to 1).</summary>
    public float Deadzone { get; }

    /// <summary>Turn-stick deflection that snaps (0 to 1).</summary>
    public float SnapThreshold { get; }

    /// <summary>The turn stick must come back within this deflection before the next snap (unless held for
    /// <see cref="SnapRepeat"/>).</summary>
    public float SnapRearm { get; }
}
