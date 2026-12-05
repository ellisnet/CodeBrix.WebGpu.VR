using CodeBrix.WebGpu.VR.Animation.Paths;

namespace CodeBrix.WebGpu.VR.Animation.Models;

/// <summary>What a path-travel binding (<see cref="DrawingAnimations.BindAlongPath(DrawingElement, PathGeometry, CodeBrix.WebGpu.VR.Animation.Animation.KeyframeTrack{float}, PathTravelOptions)"/>) carries into a drawing's description: the path and the options (its progress track is the binding's track).</summary>
/// <param name="Path">The path.</param>
/// <param name="Options">The options (a private copy).</param>
internal sealed record PathTravelDescription(PathGeometry Path, PathTravelOptions Options);
