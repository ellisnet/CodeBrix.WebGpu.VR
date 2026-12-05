using CodeBrix.WebGpu.VR.Animation.Cbds;

namespace CodeBrix.WebGpu.VR.Animation.Native;

/// <summary>A place a session's description goes when it is committed (a panel the native layer attached it to: #103, #106).</summary>
internal interface IDrawingCommitTarget
{
    /// <summary>Receives a committed description.</summary>
    /// <param name="session">The session.</param>
    /// <param name="description">Its description, captured at the commit.</param>
    void Commit(DrawingSession session, DrawingDescription description);
}
