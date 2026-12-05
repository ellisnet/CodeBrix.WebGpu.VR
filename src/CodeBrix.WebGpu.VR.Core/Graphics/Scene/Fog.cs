namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// Distance fog (<see cref="Scene.Fog"/>): the share of fog rises smoothly from 0 at <see cref="Start"/> to
/// <see cref="MaxAmount"/> at <see cref="End"/> metres from the eye, towards <see cref="Color"/>, which is also the sky's
/// colour at the horizon and the colour the eye images are cleared to. Fog applies to models, meshes and the ground.
/// </summary>
public sealed class Fog
{
    /// <summary>The fog colour (linear). Default (0.56, 0.65, 0.74), a hazy blue-grey.</summary>
    public Color4 Color { get; set; } = new Color4(0.56f, 0.65f, 0.74f);

    /// <summary>Where the fog starts, metres. Default 25.</summary>
    public float Start { get; set; } = 25f;

    /// <summary>Where it reaches <see cref="MaxAmount"/>, metres (beyond <see cref="Start"/>). Default 140.</summary>
    public float End { get; set; } = 140f;

    /// <summary>The most fog there is, 0 to 1 (1: far things vanish into the fog colour). Default 1.</summary>
    public float MaxAmount { get; set; } = 1f;
}
