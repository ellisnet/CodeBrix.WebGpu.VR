namespace CodeBrix.WebGpu.VR;

/// <summary>Where the session's loading display is (<see cref="LoadingState.Phase"/>).</summary>
public enum LoadingPhase
{
    /// <summary>No loading display: the world is shown.</summary>
    Idle = 0,

    /// <summary>The field is covering the world.</summary>
    FadingIn = 1,

    /// <summary>The field covers everything; the application loads (the world is not drawn, models load at full
    /// speed).</summary>
    Loading = 2,

    /// <summary>Everything asked for is ready; what stalls on first use is being done under the field (the world is
    /// drawn completely, unseen).</summary>
    Warming = 3,

    /// <summary>The field is uncovering the world.</summary>
    FadingOut = 4,
}
