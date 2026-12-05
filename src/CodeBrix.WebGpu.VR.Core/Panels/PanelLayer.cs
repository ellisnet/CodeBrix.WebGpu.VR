namespace CodeBrix.WebGpu.VR;

/// <summary>
/// Whether the scene can hide a panel.
/// </summary>
public enum PanelLayer
{
    /// <summary>Part of the scene: nearer things hide it (a sign on a tree).</summary>
    Scene = 0,

    /// <summary>Drawn over the scene, never hidden by it (text the player must read).</summary>
    Overlay = 1,
}
