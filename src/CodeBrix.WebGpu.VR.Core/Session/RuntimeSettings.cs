using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// The settings of a running session (<see cref="VrSession.Settings"/>, <see cref="VrSession.ApplySettings"/>).
/// </summary>
/// <remarks>
/// While a session runs this build changes only <see cref="EyeSeparation"/>, <see cref="RecentreOnPutOn"/> and
/// <see cref="Multiview"/>; a
/// change of any other is refused with <see cref="VrStatus.Unsupported"/> (they are fixed when the session opens,
/// through <see cref="SessionOptions"/>).
/// </remarks>
public sealed class RuntimeSettings
{
    /// <summary>The default of <see cref="Multiview"/>.</summary>
    public const MultiviewMode DefaultMultiview = MultiviewMode.Auto;

    /// <summary>The eye separation for the stereo views.</summary>
    public EyeSeparation EyeSeparation { get; set; } = EyeSeparation.FollowLenses;

    /// <summary>The eye resolution.</summary>
    public RenderScale RenderScale { get; set; } = RenderScale.Default;

    /// <summary>Late latching: the lens correction is submitted this long before vblank with the newest head
    /// orientation (null: off).</summary>
    public TimeSpan? LateLatch { get; set; } = TimeSpan.FromMilliseconds(5.5);

    /// <summary>The lens correction method.</summary>
    public LensCorrection LensCorrection { get; set; } = LensCorrection.PerPixel;

    /// <summary>Reproject with the newest orientation just before presenting.</summary>
    public bool Reproject { get; set; } = true;

    /// <summary>Recentre when the headset is put on.</summary>
    public bool RecentreOnPutOn { get; set; } = true;

    /// <summary>HOLD TO STRAIGHTEN: an active controller held still at its alignment place gets its heading from
    /// the cameras.</summary>
    public bool HoldToStraighten { get; set; } = true;

    /// <summary>STRAIGHTEN ON RETURN: an active controller back in view after a while gets its heading from the
    /// cameras when it is clearly off.</summary>
    public bool StraightenOnReturn { get; set; } = true;

    /// <summary>
    /// Whether both eyes are drawn in one pass (<see cref="MultiviewMode"/>; may change while the session runs). Default
    /// <see cref="DefaultMultiview"/>.
    /// </summary>
    public MultiviewMode Multiview { get; set; } = DefaultMultiview;

    internal Interop.NRuntimeSettings ToNative()
    {
        return new Interop.NRuntimeSettings
        {
            Size = (uint)System.Runtime.InteropServices.Marshal.SizeOf<Interop.NRuntimeSettings>(),
            EyeSeparationMode = (uint)EyeSeparation.Mode,
            EyeSeparationMm = EyeSeparation.Millimetres,
            RenderScaleMode = RenderScale.IsDynamic ? 1u : 0u,
            RenderScale = RenderScale.Scale,
            DynMin = RenderScale.Min,
            DynMax = RenderScale.Max,
            DynStart = RenderScale.Scale,
            DynTargetMs = RenderScale.TargetMs,
            LateLatchMs = LateLatch.HasValue ? (float)LateLatch.Value.TotalMilliseconds : 0f,
            Distortion = (uint)LensCorrection,
            Reproject = Interop.Native.Flag(Reproject),
            RecentreOnPutOn = Interop.Native.Flag(RecentreOnPutOn),
            HoldToStraighten = Interop.Native.Flag(HoldToStraighten),
            StraightenOnReturn = Interop.Native.Flag(StraightenOnReturn),
            Multiview = (byte)Multiview,
        };
    }

    internal static RuntimeSettings FromNative(in Interop.NRuntimeSettings n)
    {
        return new RuntimeSettings
        {
            EyeSeparation = n.EyeSeparationMode switch
            {
                1 => EyeSeparation.Calibration,
                2 => EyeSeparation.Fixed(n.EyeSeparationMm),
                _ => EyeSeparation.FollowLenses,
            },
            RenderScale = n.RenderScaleMode == 1 ? RenderScale.Dynamic(n.DynMin, n.DynMax, n.DynStart, n.DynTargetMs) : RenderScale.Fixed(n.RenderScale),
            LateLatch = n.LateLatchMs > 0f ? TimeSpan.FromMilliseconds(n.LateLatchMs) : null,
            LensCorrection = (LensCorrection)n.Distortion,
            Reproject = n.Reproject != 0,
            RecentreOnPutOn = n.RecentreOnPutOn != 0,
            HoldToStraighten = n.HoldToStraighten != 0,
            StraightenOnReturn = n.StraightenOnReturn != 0,
            Multiview = n.Multiview <= 2 ? (MultiviewMode)n.Multiview : DefaultMultiview,
        };
    }
}
