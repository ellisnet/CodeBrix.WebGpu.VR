namespace CodeBrix.WebGpu.VR.Animation.Captions;

/// <summary>
/// What a caption's position measured against <see cref="CodeBrix.WebGpu.VR.Animation.Layout.LayoutReference.SafeArea"/>
/// (the style's default position) is measured against: the layout's safe area, or the frame kept a
/// margin from its edges. A position measured against
/// <see cref="CodeBrix.WebGpu.VR.Animation.Layout.LayoutReference.Frame"/> (a WebVTT <c>line:</c> setting) is
/// the frame itself either way.
/// </summary>
public enum CaptionPlacement
{
    /// <summary>The layout's safe area (the default, and the library's original placement).</summary>
    SafeArea = 0,

    /// <summary>
    /// The FRAME, kept <see cref="CaptionStyle.Margin"/> times the text size from each edge - the
    /// WebPlatform renderer's default placement. With a margin of 0 the default position puts the
    /// box on the frame's bottom edge.
    /// </summary>
    Frame = 1,
}
