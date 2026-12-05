namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>How texture coordinates outside 0..1 are treated (WebGPU's address modes; the values are WebGPU's).</summary>
public enum AddressMode : uint
{
    /// <summary>No value given.</summary>
    Undefined = 0,

    /// <summary>Coordinates are clamped to the edge texels.</summary>
    ClampToEdge = 1,

    /// <summary>The texture repeats.</summary>
    Repeat = 2,

    /// <summary>The texture repeats, mirrored every other time.</summary>
    MirrorRepeat = 3,
}
