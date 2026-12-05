namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>What a <see cref="StrokeOrder"/> ranks strokes by.</summary>
public enum StrokeOrderKind
{
    /// <summary>As given (the records' order).</summary>
    AsGiven = 0,

    /// <summary>By the stroke's own colour, darkest (Oklab L) first: a painter's dark-to-light build-up.</summary>
    DarkToLight = 1,

    /// <summary>By the stroke's own colour, lightest first.</summary>
    LightToDark = 2,

    /// <summary>By position, through a formation arrival order.</summary>
    Positional = 3,

    /// <summary>By your own key per record.</summary>
    Key = 4,
}
