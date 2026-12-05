using CodeBrix.WebGpu.VR.Animation.Formations;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// One stage of a <see cref="PaintingTimeline"/> ("wash", "block-in", "detail", ...): when its
/// strokes start, the order they come in, how the starts bunch, and how long one stroke takes.
/// Checked when it is added to a timeline.
/// </summary>
public sealed class PaintingStage
{
    /// <summary>A stage with the default profile, its strokes as given.</summary>
    /// <param name="name">The stage's name: its cue's name. Not empty, unique in the timeline.</param>
    /// <param name="firstTime">When its first stroke starts, session seconds.</param>
    /// <param name="lastTime">When its last stroke starts (not before the first).</param>
    /// <param name="minStrokeDuration">The shortest time one stroke takes to paint on, seconds (0 or more).</param>
    /// <param name="maxStrokeDuration">The longest (not below the shortest; both 0 = each stroke appears whole).</param>
    public PaintingStage(string name, double firstTime, double lastTime, double minStrokeDuration, double maxStrokeDuration)
    {
        Name = name;
        FirstTime = firstTime;
        LastTime = lastTime;
        MinStrokeDuration = minStrokeDuration;
        MaxStrokeDuration = maxStrokeDuration;
    }

    /// <summary>The stage's name: its cue's name.</summary>
    public string Name { get; }

    /// <summary>When its first stroke starts, session seconds.</summary>
    public double FirstTime { get; }

    /// <summary>When its last stroke starts.</summary>
    public double LastTime { get; }

    /// <summary>The shortest time one stroke takes; each stroke's is drawn uniformly between the two.</summary>
    public double MinStrokeDuration { get; }

    /// <summary>The longest time one stroke takes.</summary>
    public double MaxStrokeDuration { get; }

    /// <summary>How the starts bunch over the span (the arrival schedule's rate); <c>null</c> for the default profile.</summary>
    public ArrivalRateProfile Profile { get; private set; }

    /// <summary>The order its strokes come in (<see cref="StrokeOrder.AsGiven"/> by default).</summary>
    public StrokeOrder Order { get; private set; } = StrokeOrder.AsGiven;

    /// <summary>The same stage with another order (this stage, changed).</summary>
    /// <param name="order">The order; or <c>null</c> for as given.</param>
    /// <returns>This stage.</returns>
    public PaintingStage WithOrder(StrokeOrder order)
    {
        Order = order ?? StrokeOrder.AsGiven;
        return this;
    }

    /// <summary>The same stage with a rate profile (this stage, changed).</summary>
    /// <param name="profile">The profile; or <c>null</c> for the default.</param>
    /// <returns>This stage.</returns>
    public PaintingStage WithProfile(ArrivalRateProfile profile)
    {
        Profile = profile;
        return this;
    }
}
