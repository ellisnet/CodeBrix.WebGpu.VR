namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>What <see cref="DrawingSvgShape.BindDocumentAnimations"/> carries into a description: the shape whose document clock follows the drawing's time.</summary>
/// <param name="Shape">The SVG shape.</param>
internal sealed record SvgClockDescription(DrawingSvgShape Shape);
