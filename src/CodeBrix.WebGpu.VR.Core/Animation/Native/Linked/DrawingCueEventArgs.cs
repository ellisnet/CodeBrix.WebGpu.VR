using System;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>What a drawing event says (<see cref="DrawingCueEventArgs.Kind"/>).</summary>
public enum DrawingCueKind
{
    /// <summary>The drawing's time entered a cue of its timeline.</summary>
    Entered = 0,

    /// <summary>The drawing's time left a cue.</summary>
    Left = 1,

    /// <summary>A playback that does not loop reached its end.</summary>
    PlaybackEnded = 2,
}

/// <summary>A drawing's timeline cue entered or left, or its playback ended (raised by <see cref="Panel.DrawingCue"/> on the thread that calls <see cref="VrSession.DispatchEvents"/>).</summary>
public sealed class DrawingCueEventArgs : EventArgs
{
    internal DrawingCueEventArgs(DrawingSession session, DrawingCueKind kind, string cue, double sessionTime)
    {
        Session = session;
        Kind = kind;
        Cue = cue ?? String.Empty;
        SessionTime = sessionTime;
    }

    /// <summary>The drawing.</summary>
    public DrawingSession Session { get; }

    /// <summary>What happened.</summary>
    public DrawingCueKind Kind { get; }

    /// <summary>The cue's name (empty for <see cref="DrawingCueKind.PlaybackEnded"/>).</summary>
    public string Cue { get; }

    /// <summary>The VR session's time of the frame it happened in, seconds.</summary>
    public double SessionTime { get; }
}

/// <summary>A drawing's native clock as the last frame left it (<see cref="Panel.DrawingClock"/>).</summary>
public sealed class DrawingClockState
{
    internal DrawingClockState(double time, bool isPlayback, bool isPlaying, bool isAtEnd, ulong frame, ulong redraws)
    {
        Time = time;
        IsPlayback = isPlayback;
        IsPlaying = isPlaying;
        IsAtEnd = isAtEnd;
        Frame = frame;
        Redraws = redraws;
    }

    /// <summary>The drawing's time, seconds.</summary>
    public double Time { get; }

    /// <summary>Whether a playback controller drives the clock (else it is fixed at <see cref="DrawingSession.Time"/>).</summary>
    public bool IsPlayback { get; }

    /// <summary>Whether the playback is playing.</summary>
    public bool IsPlaying { get; }

    /// <summary>Whether the playback is at the end of its timeline.</summary>
    public bool IsAtEnd { get; }

    /// <summary>The VR frame this was published in.</summary>
    public ulong Frame { get; }

    /// <summary>How many times the drawing was drawn into a panel so far (it is drawn only when it changed).</summary>
    public ulong Redraws { get; }
}
