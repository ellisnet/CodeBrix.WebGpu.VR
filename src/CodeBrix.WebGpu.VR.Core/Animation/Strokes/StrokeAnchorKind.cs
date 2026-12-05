namespace CodeBrix.WebGpu.VR.Animation.Strokes;

/// <summary>What a <see cref="StrokeAnchor"/> follows.</summary>
public enum StrokeAnchorKind
{
    /// <summary>A fixed transform.</summary>
    Fixed = 0,

    /// <summary>An element's own current transform.</summary>
    FollowElement = 1,
}
