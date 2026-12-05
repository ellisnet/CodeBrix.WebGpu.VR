using CodeBrix.WebGpu.VR.Animation.Animation;
using CodeBrix.WebGpu.VR.Animation.Planes;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>A transition between two layers as set on a session: fixed at a fraction, or following a track.</summary>
/// <param name="OutgoingLayer">The layer being left.</param>
/// <param name="IncomingLayer">The layer arriving.</param>
/// <param name="Transition">The transition.</param>
/// <param name="Fraction">The fixed fraction (when <paramref name="FractionTrack"/> is null).</param>
/// <param name="FractionTrack">The fraction over the drawing's time, or null.</param>
internal sealed record LayerTransitionSetting(string OutgoingLayer, string IncomingLayer, DrawingTransition Transition, float Fraction,
    KeyframeTrack<float> FractionTrack);
