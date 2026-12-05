using System;
using System.Numerics;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation.Effects;

/// <summary>
/// A layer drawn as a painted SURFACE - the canvas's weave and the thickness of the paint, lit from a
/// chosen direction. Set it with <c>DrawingLayer.SurfaceFinish</c>. The defaults: light from the
/// upper left (225 degrees) at 35 degrees, relief 0.6, impasto 1, gloss 0.15, the default weave.
/// <para>
/// HOW IT IS DRAWN: while a finished layer is drawn, every stroke set on it (<c>BrushStrokesShape</c>)
/// also adds its paint to the layer's HEIGHT RECORD (a float per device pixel: the tip's height x
/// coverage x load x opacity x <see cref="Impasto"/> - paint piles up where strokes overlap). The
/// layer's post-process then lights the colour: height = paint + weave x (1 - smoothstep(0, 0.6,
/// paint)) (thick paint hides the canvas), the weave a function of the pixel's position in the
/// LAYER's coordinates (it stays put on the painting and scales with zoom; it fades out where its
/// threads are narrower than about two device pixels), the normal from central differences of that
/// height one device pixel either side (in layer units), the shading
/// <c>1 + relief x (dot(n, l) - dot(n_flat, l))</c> (flat areas unchanged) and a small Blinn
/// highlight on the paint, applied to the straight colour first in the post-process (before the
/// water, the frame operations, glow and shadow). It shows only where the layer drew.
/// </para>
/// <para>
/// LIMITS: only stroke sets have thickness - shapes, pictures and ownership maps on a finished layer
/// show only the weave; the height ignores masks (a stroke clipped by a mask still raises relief at
/// the mask's edge); the line and flat looks and the effects switch off draw no finish.
/// </para>
/// </summary>
public sealed class SurfaceFinish
{
    /// <summary>The direction the light comes FROM, degrees clockwise on screen from +x (225: the upper left).</summary>
    public float LightAngle { get; set; } = 225f;

    /// <summary>The light's height above the canvas, degrees (above 0, at most 90: straight above). 35.</summary>
    public float LightElevation { get; set; } = 35f;

    /// <summary>How strongly the relief shades the colour (0: not at all), at least 0. 0.6.</summary>
    public float Relief { get; set; } = 0.6f;

    /// <summary>The paint's thickness scale: 0 a smooth glaze (no paint relief), 1 thick; above 1 thicker still. 1.</summary>
    public float Impasto { get; set; } = 1f;

    /// <summary>The highlight on paint ridges, 0..1. 0.15.</summary>
    public float Gloss { get; set; } = 0.15f;

    /// <summary>The canvas's weave; <c>null</c> for a smooth ground. A default <see cref="CanvasWeave"/>.</summary>
    public CanvasWeave Weave { get; set; } = new CanvasWeave();

    /// <summary>A copy of this finish (its weave copied too).</summary>
    /// <returns>The copy.</returns>
    public SurfaceFinish Clone()
    {
        var copy = (SurfaceFinish)MemberwiseClone();
        copy.Weave = Weave?.Clone();
        return copy;
    }

    /// <summary>Checks the finish; the message says what to change.</summary>
    /// <exception cref="ArgumentException">Thrown when a value is unusable.</exception>
    public void Validate()
    {
        if (!Single.IsFinite(LightAngle)) { throw new ArgumentException("A surface finish's light angle must be finite degrees (225: from the upper left)."); }
        if (!(LightElevation > 0f && LightElevation <= 90f))
        {
            throw new ArgumentException("A surface finish's light elevation must be above 0 and at most 90 degrees (90: straight above the canvas).");
        }
        if (!(Relief >= 0f && Single.IsFinite(Relief))) { throw new ArgumentException("A surface finish's relief must be finite and not negative (0: no shading)."); }
        if (!(Impasto >= 0f && Single.IsFinite(Impasto)))
        {
            throw new ArgumentException("A surface finish's impasto must be finite and not negative (0: a smooth glaze, 1: thick paint).");
        }
        if (!(Gloss >= 0f && Gloss <= 1f)) { throw new ArgumentException("A surface finish's gloss must be a fraction, 0..1."); }
        CanvasWeave w = Weave;
        if (w != null)
        {
            if (!(w.Spacing > 0f && Single.IsFinite(w.Spacing))) { throw new ArgumentException("A canvas weave's spacing must be finite layer units above 0."); }
            if (!(w.Depth >= 0f && Single.IsFinite(w.Depth))) { throw new ArgumentException("A canvas weave's depth must be finite and not negative."); }
            if (!(w.Irregularity >= 0f && w.Irregularity <= 1f)) { throw new ArgumentException("A canvas weave's irregularity must be a fraction, 0..1."); }
            if (!Single.IsFinite(w.Angle)) { throw new ArgumentException("A canvas weave's angle must be finite degrees."); }
        }
    }

    //The unit vector TOWARDS the light, screen axes (x right, y down, z out of the canvas), in double
    internal void LightVector(out float x, out float y, out float z)
    {
        double az = LightAngle * (Math.PI / 180.0), el = LightElevation * (Math.PI / 180.0);
        x = (float)(Math.Cos(el) * Math.Cos(az));
        y = (float)(Math.Cos(el) * Math.Sin(az));
        z = (float)Math.Sin(el);
    }
}
