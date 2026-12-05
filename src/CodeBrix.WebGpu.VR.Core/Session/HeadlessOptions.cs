using System.Drawing;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// How a headless session opens (<see cref="VrSession.OpenHeadless"/>): nothing of a headset is opened; each
/// <see cref="VrSession.Step"/> runs one simulated frame (exactly one frame period), deterministically and as fast
/// as the machine allows.
/// </summary>
public sealed class HeadlessOptions
{
    /// <summary>Render on a GPU (opened without any display) so that <see cref="VrSession.CaptureEyes"/> has
    /// pictures; false (the default): everything but rendering, for logic tests on machines without a GPU.</summary>
    public bool Gpu { get; set; }

    /// <summary>Time each frame's eye passes on the GPU.</summary>
    public bool GpuTiming { get; set; }

    /// <summary>The eye image size at render scale 1 (null: the profile's panel half).</summary>
    public Size? EyeSize { get; set; }

    /// <summary>A fixed render scale (0.25 to 2). 0.7.</summary>
    public float RenderScale { get; set; } = 0.7f;

    /// <summary>The simulated frame rate, Hz. 90.</summary>
    public float FrameRate { get; set; } = 90f;

    /// <summary>The optics (made-up by default, so that any machine can run it).</summary>
    public HeadlessOptics Optics { get; set; } = HeadlessOptics.Synthetic;

    /// <summary>The rest: eye height, queue size, activation and the settings.</summary>
    public SessionOptions Base { get; set; } = new SessionOptions();
}
