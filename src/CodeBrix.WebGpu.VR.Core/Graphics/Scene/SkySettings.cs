using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>What is drawn behind everything.</summary>
public enum SkyMode
{
    /// <summary>A gradient from the horizon colour (the fog's) to <see cref="SkySettings.Zenith"/>, with the sun's disc.</summary>
    Gradient,

    /// <summary>An environment as a skybox: <see cref="SkySettings.Environment"/> (or the session's default sky), with its blur, intensity and rotation.</summary>
    Environment,

    /// <summary>Nothing: the eye images keep the fog colour they are cleared to.</summary>
    None,
}

/// <summary>The sky (<see cref="Scene.Sky"/>). Colours are linear.</summary>
public sealed class SkySettings
{
    /// <summary>Gradient (default), environment or none.</summary>
    public SkyMode Mode { get; set; } = SkyMode.Gradient;

    /// <summary>The sky's colour straight up. Default (0.22, 0.40, 0.75).</summary>
    public Vector3 Zenith { get; set; } = new Vector3(0.22f, 0.40f, 0.75f);

    /// <summary>The sky's colour at the horizon, or null (the default) for the fog colour, so that distant things fade into the sky behind them.</summary>
    public Vector3? Horizon { get; set; }

    /// <summary>Draw the sun's disc and glow in the sun's direction. Default true.</summary>
    public bool SunDisc { get; set; } = true;

    /// <summary>
    /// For <see cref="SkyMode.Environment"/>: the environment shown (null: the session's
    /// <see cref="GraphicsContext.DefaultEnvironment"/>). Not owned.
    /// </summary>
    public EnvironmentMap Environment { get; set; }

    /// <summary>For <see cref="SkyMode.Environment"/>: how blurred the environment is shown, 0 (sharp) to 1 (its roughest prefiltered level).</summary>
    public float Blur { get; set; }

    /// <summary>For <see cref="SkyMode.Environment"/> its brightness. Default 1.</summary>
    public float Intensity { get; set; } = 1f;

    /// <summary>For <see cref="SkyMode.Environment"/> its turn about +Y, radians.</summary>
    public float Rotation { get; set; }
}
