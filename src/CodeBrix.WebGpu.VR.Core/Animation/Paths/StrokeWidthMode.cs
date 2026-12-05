namespace CodeBrix.WebGpu.VR.Animation.Paths;

/// <summary>
/// How a stroke's width (and its dashes) responds to the scaling of its element - see
/// <see cref="PathStrokeStyle.WidthMode"/>.
/// </summary>
public enum StrokeWidthMode
{
    /// <summary>
    /// The width scales with the element (the default): the stroke is drawn in the element's own
    /// coordinates, so every transform between the element and the frame scales it - an element
    /// scaled up 3 times draws a line 3 times as wide, and an uneven scale gives an uneven line.
    /// </summary>
    ScalesWithElement = 0,

    /// <summary>
    /// The width is in the DRAWING'S OWN UNITS (the session's calibrated units), whatever the
    /// element's transform: the scaling applied inside the drawing - the element's own transform
    /// (an animated scale included), the transforms of the groups it is in and its layer's
    /// transform - is ignored, and an uneven scale still gives an even line. The VIEW of the
    /// drawing still applies, as it applies to everything: the calibration (the output size) and
    /// the session's camera (as the layer feels it through its parallax). The dash pattern and
    /// dash offset are in the same drawing units.
    /// </summary>
    Fixed = 1,

    /// <summary>
    /// The width is in OUTPUT PIXELS - a hairline of 1 is one pixel of the rendered frame, whatever
    /// the output size, the camera and every transform between the element and the frame. The
    /// dash pattern and dash offset are output pixels too.
    /// </summary>
    OutputPixels = 2,
}
