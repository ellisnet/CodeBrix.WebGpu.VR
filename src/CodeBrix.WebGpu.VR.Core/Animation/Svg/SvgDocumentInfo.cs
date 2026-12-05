using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>What the native parse of an SVG document answers (#113a): its box, node tree, warnings and animation facts.</summary>
internal sealed class SvgDocumentInfo
{
    /// <summary>The document's box, document coordinates.</summary>
    public DrawingRect Bounds { get; init; }

    /// <summary>The node tree.</summary>
    public DrawingSvgScene Scene { get; init; }

    /// <summary>The warnings.</summary>
    public IReadOnlyList<DrawingSvgWarning> Warnings { get; init; } = Array.Empty<DrawingSvgWarning>();

    /// <summary>Whether the document animates itself.</summary>
    public bool HasAnimations { get; init; }

    /// <summary>When its own animations end (null: never).</summary>
    public double? AnimationDuration { get; init; }

    /// <summary>SMIL animations played.</summary>
    public int SmilAnimationCount { get; init; }

    /// <summary>CSS animations played.</summary>
    public int CssAnimationCount { get; init; }

    /// <summary>Whether the root declares its size.</summary>
    public bool DeclaresSize { get; init; }

    /// <summary>The box of what it draws, or null.</summary>
    public RectangleF? DrawnBounds { get; init; }

    /// <summary>The rectangle to show it by when it declares no size, or null.</summary>
    public RectangleF? NaturalSource { get; init; }
}
