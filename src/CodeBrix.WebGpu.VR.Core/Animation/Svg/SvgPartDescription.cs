namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>What a part binding (<see cref="DrawingSvgShape.BindPart(CodeBrix.WebGpu.VR.Animation.Models.DrawingAnimations, string, CodeBrix.WebGpu.VR.Animation.Models.AnimatedProperty, CodeBrix.WebGpu.VR.Animation.Animation.KeyframeTrack{float})"/>) carries into a description: the shape and the part's id.</summary>
/// <param name="Shape">The SVG shape.</param>
/// <param name="PartId">The part's element id.</param>
internal sealed record SvgPartDescription(DrawingSvgShape Shape, string PartId);
