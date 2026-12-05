namespace CodeBrix.WebGpu.VR.Animation.Cbds;

/// <summary>The element kinds of an ELEM record (field <c>kind</c>) and the table its payload index points into.</summary>
internal enum CbdsElementKind
{
    /// <summary>A line (KLIN).</summary>
    Line = 1,

    /// <summary>An arrow (KARR).</summary>
    Arrow = 2,

    /// <summary>A circle (KCIR).</summary>
    Circle = 3,

    /// <summary>An ellipse (KELL).</summary>
    Ellipse = 4,

    /// <summary>A rectangle (KREC).</summary>
    Rectangle = 5,

    /// <summary>A polyline or polygon (KPLY).</summary>
    Polyline = 6,

    /// <summary>A path (KPTH); freehand strokes cross as paths.</summary>
    Path = 7,

    /// <summary>One line of text (KTXT).</summary>
    Text = 8,

    /// <summary>A laid-out text block (KTBK).</summary>
    TextBlock = 9,

    /// <summary>A picture (KIMG).</summary>
    Image = 10,

    /// <summary>A sprite (KSPR).</summary>
    Sprite = 11,

    /// <summary>A group (KGRP; its children are the ELEM record's child range).</summary>
    Group = 12,

    /// <summary>A particle system (KPAR).</summary>
    Particles = 13,

    /// <summary>A noise rectangle (KNOI).</summary>
    Noise = 14,

    /// <summary>One brushstroke (KBST).</summary>
    BrushStroke = 15,

    /// <summary>A set of brushstrokes (KBSS).</summary>
    BrushStrokes = 16,

    /// <summary>An SVG document placed in a rectangle (KSVG).</summary>
    Svg = 17,

    /// <summary>A Lottie animation placed in a rectangle (KLOT).</summary>
    Lottie = 18,

    /// <summary>Burned-in captions (KCAP).</summary>
    Captions = 19,

    /// <summary>A coloured ownership map (KOWN).</summary>
    Ownership = 20,
}
