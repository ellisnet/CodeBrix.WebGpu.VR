using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// SOFT ADDITIVE GLOWS IN THE 3D SCENE - lamps, sparks, markers, the light of windows at night. A RETAINED list:
/// <see cref="Begin" /> starts a new list, <see cref="Add" />, <see cref="AddOriented" /> and <see cref="AddAll" /> fill
/// it, and <see cref="End" /> sends it (one command); the native side draws that list every frame, in both eyes, until the
/// next <see cref="End" /> replaces it. The layer is in the scene from its creation until it is disposed.
/// </summary>
/// <remarks>
/// <para>
/// The look: round, brightest at the centre, a smooth falloff to zero, ADDED to what is there (order-independent). Each
/// glow faces the eye - or, added with <see cref="AddOriented" />, lies or stands fixed in the scene, stretched as its
/// <see cref="GlowFacing" /> says. An opt-in NEAR FADE (<see cref="NearFade" />, off by default) fades glows the eye comes
/// close to. Glows are tested against the depth of what is solid (hidden behind solid things) and never write depth. A
/// pulse (<see cref="GlowPulse" />) follows the native scene time. With bloom on (<see cref="BloomSettings" />), a glow's
/// intensity above the bloom threshold makes it BLOOM.
/// </para>
/// <para>
/// LIMITS: where a glow meets a surface its edge is cut hard (no soft-particle depth read); a glow is a LOOK, not a light
/// - it lights nothing around it. Not thread-safe.
/// </para>
/// </remarks>
public sealed partial class GlowLayer
{
    /// <summary>The glows the layer makes room for before it grows, when none is given.</summary>
    public const int DefaultCapacity = 256;

    private int capacity = DefaultCapacity;
    private GlowNearFade? nearFade;
    private GlowBlend blend = GlowBlend.Additive;
    private bool collecting;
    private int ignored;

    /// <summary>
    /// The near fade (null, the default: glows never fade near the eye). Sent at once (a command); applies to the list
    /// drawn now.
    /// </summary>
    public GlowNearFade? NearFade
    {
        get => nearFade;
        set
        {
            nearFade = value;
            OnOptionsChanged();
        }
    }

    /// <summary>
    /// The glows the layer makes room for before it grows (at least 16; a smaller value counts as 16). Default
    /// <see cref="DefaultCapacity" />. A list longer than this is still drawn whole.
    /// </summary>
    public int Capacity
    {
        get => capacity;
        set
        {
            capacity = Math.Max(value, 16);
            OnOptionsChanged();
        }
    }

    /// <summary>How the glows combine with what is drawn. Default <see cref="GlowBlend.Additive" />.</summary>
    public GlowBlend Blend
    {
        get => blend;
        set
        {
            blend = value;
            OnOptionsChanged();
        }
    }

    /// <summary>
    /// The list being collected (between <see cref="Begin" /> and <see cref="End" />), or the last list sent (after
    /// <see cref="End" />): each glow with its facing (<see cref="GlowFacing.Camera" /> for <see cref="Add" />). Glows of
    /// size or intensity 0 or less are not in it.
    /// </summary>
    internal List<(Glow Glow, GlowFacing Facing)> Pending { get; } = new List<(Glow Glow, GlowFacing Facing)>();

    /// <summary>True between <see cref="Begin" /> and <see cref="End" />.</summary>
    internal bool IsCollecting => collecting;

    /// <summary>Starts a new list of glows (the list drawn now stays drawn until <see cref="End" /> replaces it).</summary>
    /// <exception cref="InvalidOperationException">The layer is already between Begin and End.</exception>
    public void Begin()
    {
        if (collecting) throw new InvalidOperationException("The glow layer is already collecting; call End before Begin again.");
        Pending.Clear();
        collecting = true;
    }

    /// <summary>Adds an eye-facing glow (one of size or intensity 0 or less draws nothing). Outside Begin/End it is ignored, and the next End reports it.</summary>
    /// <param name="glow">The glow.</param>
    public void Add(in Glow glow)
    {
        if (!collecting)
        {
            ignored++;
            return;
        }

        if (glow.Size > 0f && glow.Intensity > 0f) Pending.Add((glow, GlowFacing.Camera));
    }

    /// <summary>
    /// Adds a glow that faces as <paramref name="facing" /> says: <see cref="GlowFacing.Camera" /> is <see cref="Add" />;
    /// a fixed facing lies or stands fixed in the scene, stretched by its axes. Outside Begin/End it is ignored, and the
    /// next End reports it.
    /// </summary>
    /// <param name="glow">The glow.</param>
    /// <param name="facing">How it faces.</param>
    public void AddOriented(in Glow glow, GlowFacing facing)
    {
        if (!facing.IsFixed)
        {
            Add(glow);
            return;
        }

        if (!collecting)
        {
            ignored++;
            return;
        }

        if (glow.Size > 0f && glow.Intensity > 0f) Pending.Add((glow, facing));
    }

    /// <summary>Adds several eye-facing glows.</summary>
    /// <param name="glows">The glows.</param>
    public void AddAll(IEnumerable<Glow> glows)
    {
        ArgumentNullException.ThrowIfNull(glows);
        foreach (Glow glow in glows) Add(glow);
    }

    /// <summary>Sends the glows added since <see cref="Begin" /> (one command): they replace the list drawn until now.</summary>
    /// <exception cref="InvalidOperationException">Begin was not called, or glows were added outside Begin/End (they were not sent; the others were).</exception>
    public void End()
    {
        if (!collecting) throw new InvalidOperationException("The glow layer's End was called without Begin; call Begin() first.");
        collecting = false;
        int skipped = ignored;
        ignored = 0;
        OnEnd();
        if (skipped > 0) throw new InvalidOperationException(skipped + " glow(s) were added outside Begin/End and were not sent; add glows between Begin and End.");
    }

    /// <summary>Called by <see cref="End" /> with the new list in <see cref="Pending" />: sends it to the native side.</summary>
    partial void OnEnd();

    /// <summary>Called when <see cref="NearFade" />, <see cref="Capacity" /> or <see cref="Blend" /> changes: sends the layer's options.</summary>
    partial void OnOptionsChanged();
}
