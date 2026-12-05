using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// ONE DRAWING WITH DEPTH on a panel (form 3 of the stereo panels): the drawing is drawn once for each eye with its view
/// stepped a little to the side, so that each layer's PARALLAX - how far it moves with the drawing's camera - becomes
/// how far behind (or in front of) the panel's surface it is seen. Give it to <c>Panel.Attach(session, stereo, ...)</c>
/// or <c>Panel.AttachWipe(first, second, wipe, stereo, ...)</c>.
/// </summary>
/// <remarks>
/// <para>
/// THE CONVENTION: in the right eye's picture a layer of parallax <c>p</c> lies <c>p * EyeSeparation</c> drawing units
/// (the session's calibrated units) further RIGHT than in the left eye's - which the eyes see as BEHIND the surface. So
/// with a positive separation (the default): a heads-up layer (parallax 0) stays ON the surface, ordinary layers
/// (parallax 1) are behind it, layers of larger parallax further behind, layers of NEGATIVE parallax in front of it. A
/// negative separation turns every depth round. Behind is the comfortable direction - the surface becomes a window you
/// look through - so it is the default. The step is sideways in the VIEW (after the drawing's camera), so a rolled or
/// zoomed camera still gives purely horizontal differences between the eyes. The background colour and picture, the
/// surface clear colour and the safe-area and debug overlays stay on the surface; the drawing's water refraction moves
/// as a layer of parallax 1. Put each part on the LAYER whose depth it should have (<c>session.ActiveLayer</c> chooses
/// where new shapes go: a layer added is not made active).
/// </para>
/// <para>
/// THE DEFAULT SEPARATION (<see cref="EyeSeparation"/> null) is two hundredths of the drawing's calibrated width
/// (<see cref="DefaultSeparationFraction"/>): a layer of parallax 1 lies 2 % of the panel's width "behind" - on a 1 m
/// panel at 2 m about 0.6 degrees of disparity.
/// </para>
/// <para>
/// THE LIMITS (the separation in use is scaled down, every layer in proportion, so their order of depth is kept):
/// (1) a SETTING, <see cref="MaximumDisparityDegrees"/> (2 degrees unless changed; <see cref="LimitDisparity"/> false
/// switches it off): no layer's disparity - the sideways difference between its two pictures, seen from the viewing
/// distance - beyond it; (2) ALWAYS: nothing behind the surface beyond the wearer's EYE SEPARATION measured on the
/// panel - at that much a layer is infinitely far, and more would ask the eyes to turn outwards, which they cannot.
/// WHY 2 DEGREES: judged live on the headset, the stereo sample's hand-made stereo pictures looked "very good,
/// definitely 3D" and "controllable from less 3D to more 3D" up to about 1.7 degrees behind and 0.45
/// in front at 2 m (three times the earlier 1 % default); the earlier 1-degree limit (the stereo-film rule of thumb for
/// the conflict between where the eyes focus and where they converge) held this form to about half of that. Lower it
/// for content people look at for long, or raise it for brief effects. The viewing distance is
/// <see cref="ViewingDistance"/>, or (0) the panel's distance from the eyes when it is drawn.
/// <see cref="LargestSeparation"/> works the limits out; <c>Panel.StereoDrawingState</c> says what was applied.
/// </para>
/// <para>
/// A separation of 0 is a mono drawing (one picture, one redraw). The drawing is drawn twice only in frames where it
/// changed; an unchanged one costs nothing.
/// </para>
/// </remarks>
/// <example>
/// <code>
/// // Far hills at parallax 2, the trees at 1, a heads-up score at 0 (on the surface):
/// hills.Parallax = 2f; trees.Parallax = 1f; score.Parallax = 0f;
/// panel.Attach(scene, new StereoDrawingOptions { EyeSeparation = 12f });   // 12 calibrated units
/// </code>
/// </example>
public sealed class StereoDrawingOptions
{
    /// <summary>The default separation as a fraction of the drawing's calibrated width (0.02).</summary>
    public const float DefaultSeparationFraction = 0.02f;

    /// <summary>The default of <see cref="MaximumDisparityDegrees"/> (2 degrees).</summary>
    public const float DefaultMaximumDisparityDegrees = 2f;

    private float? _eyeSeparation;
    private float _viewingDistance;
    private float _maximumDisparityDegrees = DefaultMaximumDisparityDegrees;

    /// <summary>
    /// The separation of the two views, in the drawing's calibrated units; its sign is the direction of depth (positive:
    /// layers of positive parallax behind the surface). Null (the default): <see cref="DefaultSeparationFraction"/> of the
    /// calibrated width. 0: no depth (a mono drawing). Larger values are held to the limits.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a value that is not finite.</exception>
    public float? EyeSeparation
    {
        get => _eyeSeparation;
        set
        {
            if (value.HasValue && !float.IsFinite(value.Value)) { throw new ArgumentOutOfRangeException(nameof(value), "An eye separation is a finite number of drawing units (0: no depth)."); }
            _eyeSeparation = value;
        }
    }

    /// <summary>
    /// The distance, metres, the limits are worked out at; 0 (the default): the panel's distance from the eyes in the
    /// frame the drawing is drawn in (for a world panel the viewer comes nearer to, give the nearest distance you expect).
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set to a negative value or one that is not finite.</exception>
    public float ViewingDistance
    {
        get => _viewingDistance;
        set
        {
            if (!float.IsFinite(value) || value < 0f) { throw new ArgumentOutOfRangeException(nameof(value), "A viewing distance is 0 (the panel's own) or a positive number of metres."); }
            _viewingDistance = value;
        }
    }

    /// <summary>
    /// The largest disparity of any layer, degrees of visual angle at the viewing distance (2 unless changed; above 0,
    /// at most 45). Applied while <see cref="LimitDisparity"/> is true.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when set outside (0, 45] or to a value that is not finite.</exception>
    public float MaximumDisparityDegrees
    {
        get => _maximumDisparityDegrees;
        set
        {
            if (!float.IsFinite(value) || value <= 0f || value > 45f) { throw new ArgumentOutOfRangeException(nameof(value), "The largest disparity is above 0 and at most 45 degrees."); }
            _maximumDisparityDegrees = value;
        }
    }

    /// <summary>
    /// Whether <see cref="MaximumDisparityDegrees"/> applies (true, the default). False leaves only the bound that
    /// nothing behind the surface goes beyond the eye separation (which always applies).
    /// </summary>
    public bool LimitDisparity { get; set; } = true;

    /// <summary>
    /// The largest separation (drawing units) the limits allow for a drawing whose layers' parallax reaches
    /// <paramref name="largestParallax"/> (its largest absolute value), shown <paramref name="calibratedUnitsAcross"/>
    /// units across a panel <paramref name="panelWidth"/> metres wide, seen from <paramref name="viewingDistance"/> metres
    /// by eyes <paramref name="eyeSeparationMetres"/> apart, with depth behind the surface (the default direction).
    /// </summary>
    /// <param name="panelWidth">The panel's width, metres (the drawing filling it across).</param>
    /// <param name="calibratedUnitsAcross">The drawing's calibrated width, units.</param>
    /// <param name="viewingDistance">The viewing distance, metres.</param>
    /// <param name="largestParallax">The largest absolute parallax of the drawing's layers.</param>
    /// <param name="eyeSeparationMetres">The wearer's eye separation, metres (0.063 when not known).</param>
    /// <param name="maximumDisparityDegrees">The largest-disparity setting, degrees (0: none).</param>
    /// <returns>The separation in drawing units (infinity when no layer moves).</returns>
    public static float LargestSeparation(float panelWidth, int calibratedUnitsAcross, float viewingDistance, float largestParallax, float eyeSeparationMetres = 0.063f,
        float maximumDisparityDegrees = DefaultMaximumDisparityDegrees)
    {
        if (!(panelWidth > 0f) || calibratedUnitsAcross <= 0 || !(viewingDistance > 0f)) { return 0f; }
        float p = MathF.Abs(largestParallax);
        if (p == 0f) { return float.PositiveInfinity; }
        float metresPerUnit = panelWidth / calibratedUnitsAcross;
        float limit = eyeSeparationMetres;
        if (maximumDisparityDegrees > 0f) { limit = MathF.Min(limit, viewingDistance * MathF.Tan(maximumDisparityDegrees * MathF.PI / 180f)); }
        return limit / (p * metresPerUnit);
    }
}
