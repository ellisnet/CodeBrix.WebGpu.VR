namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>What the native water renderer did in the last published frame (filled from the session's statistics).</summary>
public struct WaterRenderStats
{
    /// <summary>Scene captures taken (one per eye that sees water).</summary>
    public int Captures { get; internal set; }

    /// <summary>Surfaces drawn.</summary>
    public int Surfaces { get; internal set; }

    /// <summary>Vertices drawn (six per grid quad).</summary>
    public long Vertices { get; internal set; }

    /// <summary>The width of the capture in pixels.</summary>
    public int CaptureWidth { get; internal set; }

    /// <summary>The height of the capture in pixels.</summary>
    public int CaptureHeight { get; internal set; }

    /// <summary>The local lights whose highlights the last surface drew.</summary>
    public int LocalLights { get; internal set; }
}
