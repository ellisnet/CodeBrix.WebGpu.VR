using System;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The factory of a session's graphics resources (<c>session.Graphics</c>): models loaded from glTF, meshes and lit
/// materials, textures from pixels or encoded images, animated textures, text textures, grounds, environments and
/// procedural skies, glow layers, particle systems, wave fields, water masks and sprite batches. It keeps source A's factory names
/// (<c>LoadModel</c>, <c>CreateMesh</c>, <c>CreateMaterial</c>, <c>CreateTextureFrom*</c>, <c>CreateTextTexture</c>)
/// so that code written for CodeBrix.WebGpu.Graphics ports by changing its namespaces.
/// </summary>
/// <remarks>
/// <para>
/// There is no device here: everything is decoded and prepared on the calling thread (glTF reading, image decoding,
/// the model-data blob) and handed to the native library, which uploads it off its render thread and draws it every
/// frame. Every resource is a handle (<see cref="GraphicsResource"/>) that lives until it is disposed or the session
/// closes.
/// </para>
/// <para>
/// Every member may be called from any thread (a loading task may load models while the game runs).
/// </para>
/// </remarks>
public sealed partial class GraphicsContext
{
    internal GraphicsContext(VrSession session)
    {
        Session = session ?? throw new ArgumentNullException(nameof(session));
    }

    /// <summary>The session the resources belong to.</summary>
    internal VrSession Session { get; }

    /// <summary>Throws <see cref="ObjectDisposedException"/> when the session has closed.</summary>
    internal void ThrowIfClosed() => ObjectDisposedException.ThrowIf(Session.IsClosed, Session);
}
