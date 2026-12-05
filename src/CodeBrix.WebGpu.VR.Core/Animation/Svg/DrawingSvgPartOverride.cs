using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// What a document's OWN animations (SMIL and the CSS subset) say about one element at one time
/// (<see cref="DrawingSvg.EvaluateAnimations"/>): replacements for the element's attributes,
/// applied while the document is drawn. Every value that is not animated is left at its
/// default (<c>null</c>, or <c>false</c> for the <c>Has...</c> flags); the loaded document is never
/// changed.
/// </summary>
public sealed class DrawingSvgPartOverride
{
    internal DrawingSvgPartOverride()
    {
    }

    /// <summary>
    /// Replaces the element's own <c>transform</c> attribute (in its parent's coordinates):
    /// <c>animateTransform</c> and the CSS <c>transform</c> property (its origin included).
    /// </summary>
    public Matrix3x2? Transform { get; internal init; }

    /// <summary>
    /// <c>animateMotion</c>'s supplemental transform, applied on top of (outside) the element's
    /// transform: the element is drawn at parent x motion x transform.
    /// </summary>
    public Matrix3x2? Motion { get; internal init; }

    /// <summary>Replaces the element's <c>opacity</c> (0..1).</summary>
    public float? Opacity { get; internal init; }

    /// <summary>Indicates whether the fill paint is animated (<see cref="Fill"/> then holds it; <c>null</c> = <c>none</c>).</summary>
    public bool HasFill { get; internal init; }

    /// <summary>The animated fill colour when <see cref="HasFill"/> is set; <c>null</c> for <c>none</c>.</summary>
    public Color? Fill { get; internal init; }

    /// <summary>Replaces <c>fill-opacity</c> (0..1).</summary>
    public float? FillOpacity { get; internal init; }

    /// <summary>Indicates whether the stroke paint is animated (<see cref="Stroke"/> then holds it; <c>null</c> = <c>none</c>).</summary>
    public bool HasStroke { get; internal init; }

    /// <summary>The animated stroke colour when <see cref="HasStroke"/> is set; <c>null</c> for <c>none</c>.</summary>
    public Color? Stroke { get; internal init; }

    /// <summary>Replaces <c>stroke-opacity</c> (0..1).</summary>
    public float? StrokeOpacity { get; internal init; }

    /// <summary>Replaces <c>stroke-width</c> (never negative).</summary>
    public float? StrokeWidth { get; internal init; }

    /// <summary>Replaces <c>stroke-dashoffset</c>.</summary>
    public float? StrokeDashOffset { get; internal init; }

    /// <summary>Indicates whether the dash array is animated (<see cref="StrokeDashArray"/> then holds it; <c>null</c> = <c>none</c>).</summary>
    public bool HasStrokeDashArray { get; internal init; }

    /// <summary>The animated dash lengths when <see cref="HasStrokeDashArray"/> is set; <c>null</c> for <c>none</c>.</summary>
    public IReadOnlyList<float> StrokeDashArray { get; internal init; }

    /// <summary>
    /// <c>display</c>: <c>false</c> hides the element and everything in it; <c>null</c> when not animated
    /// (an animation never shows an element the document hides).
    /// </summary>
    public bool? Visible { get; internal init; }

    /// <summary>
    /// <c>visibility</c> (an INHERITED property): <c>false</c> hides the element's own drawing and that of
    /// the elements inside it that do not set their own visibility; <c>true</c> shows them.
    /// </summary>
    public bool? Visibility { get; internal init; }
}
