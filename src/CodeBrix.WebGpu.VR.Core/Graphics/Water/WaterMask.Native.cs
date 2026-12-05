namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the water mask: its handle (a coverage picture kept natively).</summary>
public sealed partial class WaterMask : GraphicsResource
{
    internal WaterMask(VrSession session, ulong handle, WaterCoverage coverage)
        : base(session, handle, "water mask")
    {
        Coverage = coverage;
    }
}
