namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// A colour mixed over the whole view (<see cref="Scene.Fade"/>), for transports and level changes. At
/// <see cref="Amount"/> 1 the scene is not drawn at all (a full fade costs nothing).
/// </summary>
public sealed class FadeSettings
{
    /// <summary>The colour faded to (linear RGB; alpha is ignored). Default black.</summary>
    public Color4 Color { get; set; } = Color4.Black;

    /// <summary>0 (no fade) to 1 (only the colour). Default 0.</summary>
    public float Amount { get; set; }
}
