using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The native half of the glow layer: its handle, its visibility and the commands.</summary>
/// <remarks>COST: 43 glows about 0.3 ms on the development GPU; nothing until the first layer is made.</remarks>
public sealed partial class GlowLayer : GraphicsResource
{
    private bool visible = true;

    internal GlowLayer(VrSession session, ulong handle, int capacity)
        : base(session, handle, "glow layer")
    {
        this.capacity = Math.Max(capacity, 16);
    }

    /// <summary>True when the layer's glows are drawn (a command; VR addition). Default true.</summary>
    public bool Visible
    {
        get => visible;
        set
        {
            visible = value;
            OnOptionsChanged();
        }
    }

    partial void OnOptionsChanged()
    {
        ThrowIfDisposed();
        Vector2 fade = nearFade?.ShaderTerms ?? Vector2.Zero;
        NativeCall.Check(
            NativeMethods.cbhmd_glow_layer_options_set(Session.Native, Handle, (uint)blend, Interop.Native.Flag(nearFade.HasValue), fade.X, fade.Y, Interop.Native.Flag(visible)),
            "Setting a glow layer's options");
    }

    partial void OnEnd()
    {
        ThrowIfDisposed();
        NGlow[] glows = new NGlow[Pending.Count];
        for (int index = 0; index < glows.Length; index++)
        {
            (Glow glow, GlowFacing facing) = Pending[index];
            GlowPulse pulse = glow.Pulse ?? new GlowPulse(0f, 0f, 0f);
            glows[index] = new NGlow
            {
                Position = Interop.Native.FromVector3(glow.Position),
                Size = MathF.Max(glow.Size, 0f),
                Color = Interop.Native.FromVector3(Vector3.Max(glow.Color, Vector3.Zero)),
                Intensity = MathF.Max(glow.Intensity, 0f),
                HasPulse = Interop.Native.Flag(glow.Pulse.HasValue),
                Facing = Interop.Native.Flag(facing.IsFixed),
                PulseRate = pulse.Rate,
                PulseDepth = Math.Clamp(pulse.Depth, 0f, 1f),
                PulsePhase = pulse.Phase,
                Right = Interop.Native.FromVector3(facing.Right),
                Up = Interop.Native.FromVector3(facing.Up),
            };
        }

        Send(glows);
    }

    private unsafe void Send(NGlow[] glows)
    {
        fixed (NGlow* p = glows)
        {
            NativeCall.Check(NativeMethods.cbhmd_glow_layer_set(Session.Native, Handle, glows.Length > 0 ? p : null, (uint)glows.Length), "Setting a glow layer's glows");
        }
    }
}
