using System;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// Static SVG features that change how an EXISTING document draws, each switched on by the
/// consumer (<see cref="DrawingSvg.Features"/>, set before loading). Off by default, so a document
/// that uses them draws exactly as it always did until they are asked for.
/// </summary>
[Flags]
public enum DrawingSvgFeatures
{
    /// <summary>None of the features (the default): such properties are ignored.</summary>
    None = 0,

    /// <summary>
    /// <c>mix-blend-mode</c> (every CSS value, <c>plus-lighter</c> included) and <c>isolation</c> on
    /// elements - as a presentation attribute, in <c>style=""</c> or from a rule of the document's
    /// <c>&lt;style&gt;</c>. The document as a whole is isolated (its elements blend with its own
    /// content, not with what the drawing has below it).
    /// </summary>
    MixBlendModes = 1,

    /// <summary>
    /// <c>vector-effect="non-scaling-stroke"</c> on rect, circle, ellipse, line, polyline, polygon and
    /// path (not inherited): such a stroke keeps its width in DRAWING units - neither the viewBox's
    /// scale, the document's transforms, a <see cref="DrawingSvgShape"/>'s fit nor its part
    /// overrides scale it; a session's camera still does (the fixed-width stroke rule).
    /// </summary>
    NonScalingStrokes = 2,

    /// <summary>Every feature above.</summary>
    All = MixBlendModes | NonScalingStrokes,
}
