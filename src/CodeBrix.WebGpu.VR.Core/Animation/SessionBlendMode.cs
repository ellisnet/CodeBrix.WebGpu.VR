namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// How something drawn combines with what is already below it: an element with the elements
/// drawn before it on its layer (<c>DrawingElement.BlendMode</c>), a layer with the layers below
/// it (<c>DrawingLayer.BlendMode</c>), or a whole session's picture with what the canvas already
/// holds when it is rendered (<see cref="SessionRenderOptions.BlendMode"/>).
/// <para>
/// The mix modes (multiply, screen, overlay, darken, lighten) use the W3C compositing formulas
/// on the encoded (gamma-encoded sRGB) values with source-over compositing, as both packages'
/// canvases implement them; <see cref="Add"/> adds the colours, clamped. <see cref="Normal"/>
/// (the default) is ordinary source-over drawing and takes exactly the drawing path that was
/// used before blend modes existed.
/// </para>
/// </summary>
public enum SessionBlendMode
{
    /// <summary>Drawn over what is below (the default).</summary>
    Normal = 0,

    /// <summary>The colours multiplied: never lighter than either (ink on paper).</summary>
    Multiply = 1,

    /// <summary>The inverse of multiplying the inverses: never darker than either (light on a screen).</summary>
    Screen = 2,

    /// <summary>Multiply where what is below is dark, screen where it is light.</summary>
    Overlay = 3,

    /// <summary>The darker of the two, per channel.</summary>
    Darken = 4,

    /// <summary>The lighter of the two, per channel.</summary>
    Lighten = 5,

    /// <summary>The colours added (light added to light), clamped.</summary>
    Add = 6,
}
