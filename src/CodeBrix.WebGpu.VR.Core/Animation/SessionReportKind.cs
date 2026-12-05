namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// What a <see cref="SessionReport"/> is about. New kinds may be added as the library learns to
/// report more; code that switches on the kind should keep a default branch.
/// </summary>
public enum SessionReportKind
{
    /// <summary>A message the application added itself (<c>DrawingSession.AddReport</c>).</summary>
    Application = 0,

    /// <summary>
    /// Text drawn or laid out by the session uses characters its font does not have; they are
    /// drawn by the text's missing-character mode (the font's own <c>.notdef</c> glyph by default).
    /// </summary>
    MissingCharacters = 1,

    /// <summary>
    /// A ripple field seen through a refraction or a reflection had more live drops at the render's
    /// time than <c>RippleField.MaxLiveDrops</c>; the weakest at that time were left out.
    /// </summary>
    Water = 2,

    /// <summary>
    /// A loaded document the session draws (an SVG element or a Lottie animation) has something it
    /// does not draw or play as written - one report per warning of the document, prefixed
    /// <c>"SVG document: "</c> or <c>"Lottie document: "</c>;
    /// made only while <c>DrawingSession.ReportsDocumentWarnings</c> is on.
    /// </summary>
    DocumentWarning = 3,
}
