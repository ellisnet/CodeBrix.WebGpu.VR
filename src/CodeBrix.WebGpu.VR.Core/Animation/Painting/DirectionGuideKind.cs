namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>What a <see cref="DirectionGuide"/> gives at a point.</summary>
public enum DirectionGuideKind
{
    /// <summary>Along a path: its tangent at the nearest point.</summary>
    Along = 0,

    /// <summary>Round a point: the tangent of a circle about it, turned by an inward angle (a swirl or a spiral).</summary>
    Around = 1,

    /// <summary>Away from (and so towards) a point: rays of light, a halo.</summary>
    Radial = 2,

    /// <summary>One direction.</summary>
    Fixed = 3,
}
