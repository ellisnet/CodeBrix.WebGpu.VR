using System;
using CodeBrix.WebGpu.VR.Animation.Effects;
using CodeBrix.WebGpu.VR.Animation.Planes;
using CodeBrix.WebGpu.VR.Animation.Rendering;

namespace CodeBrix.WebGpu.VR.Animation;

/// <summary>
/// A WIPE with a soft edge between any two renders - two sessions, or ONE session rendered twice
/// with different <see cref="SessionRenderOptions"/> (a flat look wiping into the authored drawing,
/// a line drawing into colour) - as a straight edge at any angle or a circle growing from a point
/// (an iris). At <see cref="Progress"/> 0 only the first render is drawn, at 1 only the second; in
/// between the edge has travelled that fraction of the way across the canvas, with a soft band
/// <see cref="Softness"/> canvas pixels wide where the two blend (a smoothstep ramp). Everything is
/// a function of what is passed in: the application animates the progress from its frame's time.
/// <para>
/// HOW IT IS DRAWN: each render is drawn into a picture of the canvas's size; the first is cut away
/// where the edge has wholly passed (it still shows under the band), the second is weighed by the
/// band's ramp (its alpha times the weight), and the two are put on the canvas in that order -
/// each with its own options' blend mode and opacity. For opaque pictures the band is an exact
/// cross-fade. The weights are <see cref="ToTransition"/>'s (<see cref="DrawingTransition.AngledWipe"/>
/// or <see cref="DrawingTransition.Iris"/> with the <see cref="DrawingWipeProfile.Smooth"/> profile,
/// in canvas pixels): shared managed arithmetic, the same in both packages. At progress 0 and 1
/// the one render is drawn straight onto the canvas, exactly as a plain render. While
/// 0 &lt; progress &lt; 1 both renders are drawn in full. The overlays of each session are part of
/// its picture.
/// </para>
/// </summary>
public sealed class SessionWipe
{
    private float _progress;
    private float _softness = 48f;

    /// <summary>A left-to-right wipe at progress 0 with a 48-pixel soft band.</summary>
    public SessionWipe()
    {
        Edge = WipeEdge.Line(0f);
    }

    /// <summary>A wipe at a progress with an edge and a softness.</summary>
    /// <param name="progress">How far the wipe has gone, 0..1.</param>
    /// <param name="edge">The shape of the edge.</param>
    /// <param name="softness">The width of the soft band, canvas pixels (0 for a hard edge).</param>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when <paramref name="progress"/> is NaN or outside 0..1, or <paramref name="softness"/> is negative or not finite.</exception>
    public SessionWipe(float progress, WipeEdge edge, float softness = 48f)
    {
        Progress = progress;
        Edge = edge;
        Softness = softness;
    }

    /// <summary>How far the wipe has gone, 0..1 (0 by default).</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to NaN or a value outside 0..1.</exception>
    public float Progress
    {
        get => _progress;
        set
        {
            if (Single.IsNaN(value) || value < 0f || value > 1f) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _progress = value;
        }
    }

    /// <summary>The shape of the edge (a left-to-right line by default).</summary>
    public WipeEdge Edge { get; set; }

    /// <summary>The width of the soft band, canvas pixels; 0 for a hard edge (48 by default).</summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a negative or non-finite value.</exception>
    public float Softness
    {
        get => _softness;
        set
        {
            if (!(value >= 0f) || !Single.IsFinite(value)) { throw new ArgumentOutOfRangeException(nameof(value)); }
            _softness = value;
        }
    }

    /// <summary>
    /// The wipe as a plane transition in canvas pixels (its weights are this wipe's):
    /// <see cref="DrawingTransition.AngledWipe"/> for a line, <see cref="DrawingTransition.Iris"/> for a
    /// circle, both with the <see cref="DrawingWipeProfile.Smooth"/> profile - for wiping between two
    /// exported frames with <c>Apply(from, to, ..., Progress)</c>.
    /// </summary>
    /// <returns>The transition.</returns>
    public DrawingTransition ToTransition()
        => Edge.Kind == WipeEdgeKind.Circle
            ? DrawingTransition.Iris(Edge.Center, _softness, DrawingWipeProfile.Smooth)
            : DrawingTransition.AngledWipe(Edge.AngleDegrees, _softness, DrawingWipeProfile.Smooth);

    //Cuts the two pictures (straight RGBA bytes) by the wipe's weights: the first is kept where the
    //  edge has not wholly passed (weight below 1), the second's alpha is multiplied by the weight
    internal void Cut(byte[] first, byte[] second, int width, int height)
    {
        float[] weights = ToTransition().GetWipeWeights(width, height, _progress);
        for (int i = 0, o = 3; i < weights.Length; i++, o += 4)
        {
            float w = weights[i];
            if (first != null && w >= 1f)
            {
                first[o - 3] = 0;
                first[o - 2] = 0;
                first[o - 1] = 0;
                first[o] = 0;
            }
            if (second != null)
            {
                if (!(w > 0f))
                {
                    second[o - 3] = 0;
                    second[o - 2] = 0;
                    second[o - 1] = 0;
                    second[o] = 0;
                }
                else if (w < 1f)
                {
                    second[o] = PlaneKernels.UnitToByte(second[o] / 255f * w);
                }
            }
        }
    }

    //A picture drawn onto a transparent canvas of the size, as straight RGBA bytes (null: none)

}
