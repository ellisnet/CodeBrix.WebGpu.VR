using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Animation.Cbds;

/// <summary>
/// A session's description captured at a commit: the CBDS blob (resources named by handle) and the resources it
/// names, in the order of its RSRC section (pictures - <see cref="Images.ImageSource"/>; the native layer uploads
/// each once, keyed by its handle).
/// </summary>
internal sealed class DrawingDescription
{
    private DrawingDescription(byte[] blob, IReadOnlyList<CbdsResourceSlot> slots, IReadOnlyList<Text.FontRegistry.Registration> fonts)
    {
        Blob = blob;
        Slots = slots;
        Fonts = fonts;
        var resources = new object[slots.Count];
        for (int i = 0; i < resources.Length; i++) { resources[i] = slots[i].Key; }
        Resources = resources;
    }

    /// <summary>The CBDS blob.</summary>
    public byte[] Blob { get; }

    /// <summary>The resources the blob names, in RSRC order.</summary>
    public IReadOnlyList<object> Resources { get; }

    /// <summary>How each resource crosses (its RSRC record's values and contents), in RSRC order.</summary>
    public IReadOnlyList<CbdsResourceSlot> Slots { get; }

    /// <summary>The font registrations the FONT records name, in their order (their files cross as native fonts).</summary>
    public IReadOnlyList<Text.FontRegistry.Registration> Fonts { get; }

    /// <summary>Captures a session (resources by handle, not embedded).</summary>
    /// <param name="session">The session.</param>
    /// <returns>The description.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="session"/> is null.</exception>
    /// <exception cref="InvalidOperationException">Thrown when something in the drawing cannot cross (the message says what).</exception>
    public static DrawingDescription Capture(DrawingSession session)
    {
        byte[] blob = CbdsWriter.WriteWithSlots(session, out IReadOnlyList<CbdsResourceSlot> slots, out IReadOnlyList<Text.FontRegistry.Registration> fonts);
        return new DrawingDescription(blob, slots, fonts);
    }
}
