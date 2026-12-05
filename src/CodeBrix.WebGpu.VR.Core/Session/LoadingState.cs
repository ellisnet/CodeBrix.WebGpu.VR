using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>The session's loading state as its last frame left it (<see cref="SessionLoading.State"/>).</summary>
public sealed class LoadingState
{
    internal LoadingState(in Interop.NLoadingState n)
    {
        Phase = (LoadingPhase)n.Phase;
        Cover = n.Cover;
        EndRequested = (LoadingEnd)n.End;
        Elapsed = TimeSpan.FromSeconds(n.Seconds);
        Models = (int)n.Models;
        ModelsDone = (int)n.ModelsDone;
        InstancesWaiting = (int)n.InstancesWaiting;
        LodsWaiting = (int)n.LodsWaiting;
        WarmFrames = (int)n.WarmFrames;
        WarmPipelines = (int)n.WarmPipelines;
        MissedWhileUp = n.MissedWhileUp;
        Completed = (int)n.Completed;
        LastDuration = TimeSpan.FromSeconds(n.LastSeconds);
    }

    /// <summary>The phase.</summary>
    public LoadingPhase Phase { get; }

    /// <summary>Whether the loading display is up (any phase but <see cref="LoadingPhase.Idle"/>).</summary>
    public bool IsActive => Phase != LoadingPhase.Idle;

    /// <summary>How much of the view the field covers now, 0 to 1.</summary>
    public float Cover { get; }

    /// <summary>The end asked for, if any.</summary>
    public LoadingEnd EndRequested { get; }

    /// <summary>Time since the display was asked for (zero while idle).</summary>
    public TimeSpan Elapsed { get; }

    /// <summary>Models the scene knows.</summary>
    public int Models { get; }

    /// <summary>Of them, made (ready to draw) or failed.</summary>
    public int ModelsDone { get; }

    /// <summary>Instances with changes waiting for a model still being made.</summary>
    public int InstancesWaiting { get; }

    /// <summary>Levels of detail waiting for a model still being made.</summary>
    public int LodsWaiting { get; }

    /// <summary>Warming frames of the current or last loading.</summary>
    public int WarmFrames { get; }

    /// <summary>Model pipelines made while warming (of the current or last loading).</summary>
    public int WarmPipelines { get; }

    /// <summary>Frames that reached the display at least one refresh late while the loading display was up, over the
    /// session (each late frame counts once; they do not show on its uniform field).</summary>
    public ulong MissedWhileUp { get; }

    /// <summary>Loadings completed in this session.</summary>
    public int Completed { get; }

    /// <summary>How long the last completed loading took, from its begin to the start of its fade-out.</summary>
    public TimeSpan LastDuration { get; }
}
