using CodeBrix.WebGpu.VR.Animation.Native.Linked;

namespace CodeBrix.WebGpu.VR;

/// <summary>The 2D drawing layer's part of the VR session (compiled with the 2D contract).</summary>
public sealed partial class VrSession
{
    // Sends the changes of the drawings shown on this session's panels that wait
    partial void FlushDrawings() => NativeSessionDrawings.Find(this)?.Flush();

    // Brings the playback controllers that drive drawings to their native clocks
    partial void SyncDrawingClocks() => NativeSessionDrawings.Find(this)?.SyncClocks();

    // Raises a drawing's cue on the panels that show it
    partial void DispatchDrawingEvent(VrEvent e) => NativeSessionDrawings.Find(this)?.Dispatch(e);
}
