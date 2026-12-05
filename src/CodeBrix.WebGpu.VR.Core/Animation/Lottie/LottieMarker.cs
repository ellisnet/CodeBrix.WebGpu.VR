using System;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>A marker of a Lottie document (its "markers"): a name, the frame it starts at and its length in frames (0 for a point in time).</summary>
public sealed class LottieMarker : IEquatable<LottieMarker>
{
    /// <summary>Creates a marker.</summary>
    /// <param name="name">The name (Lottie "cm").</param>
    /// <param name="frame">The frame it starts at (Lottie "tm").</param>
    /// <param name="duration">Its length in frames (Lottie "dr"; 0 for a point in time).</param>
    public LottieMarker(string name, double frame, double duration)
    {
        Name = name ?? string.Empty;
        Frame = frame;
        Duration = duration;
    }

    /// <summary>The marker's name, as written.</summary>
    public string Name { get; }

    /// <summary>The frame it starts at.</summary>
    public double Frame { get; }

    /// <summary>Its length in frames (0 for a point in time).</summary>
    public double Duration { get; }

    /// <summary>The frame it ends at (<see cref="Frame"/> + <see cref="Duration"/>).</summary>
    public double EndFrame => Frame + Duration;

    /// <summary>Whether another marker has the same name, frame and duration.</summary>
    /// <param name="other">The other marker.</param>
    /// <returns><c>true</c> when they are equal.</returns>
    public bool Equals(LottieMarker other) => other != null && Name == other.Name && Frame.Equals(other.Frame) && Duration.Equals(other.Duration);

    /// <inheritdoc />
    public override bool Equals(object obj) => Equals(obj as LottieMarker);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Name, Frame, Duration);

    /// <inheritdoc />
    public override string ToString() => $"{Name} ({Frame} + {Duration})";
}
