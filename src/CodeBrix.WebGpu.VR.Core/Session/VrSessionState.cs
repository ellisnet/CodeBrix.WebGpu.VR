namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Where a session is in its life.
/// </summary>
public enum VrSessionState
{
    /// <summary>Opening.</summary>
    Starting = 0,

    /// <summary>Running frames.</summary>
    Running = 1,

    /// <summary>Closing down.</summary>
    Stopping = 2,

    /// <summary>Ended by a failure (<see cref="VrSession.FailureReason"/> says why); dispose it.</summary>
    Failed = 3,

    /// <summary>Closed.</summary>
    Closed = 4,
}
