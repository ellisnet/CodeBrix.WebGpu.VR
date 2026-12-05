using CodeBrix.WebGpu.VR.Animation.Layout;

namespace CodeBrix.WebGpu.VR.Animation.Captions;

/// <summary>What a captions element (<see cref="DrawingSession.DrawCaptions"/>) describes: the cues, where they are placed and how they look.</summary>
/// <param name="Track">The cues.</param>
/// <param name="Layout">The frame and safe area, or null for the whole drawing.</param>
/// <param name="Style">The style, or null for the defaults.</param>
internal sealed record CaptionSource(CaptionTrack Track, DrawingLayout Layout, CaptionStyle Style);
