using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.Imaging;
using CodeBrix.WebGpu.VR.Animation.Images;
using CodeBrix.WebGpu.VR.Animation.Paths;
using CodeBrix.WebGpu.VR.Animation.Rendering;
using CodeBrix.WebGpu.VR.Animation.Shapes;

namespace CodeBrix.WebGpu.VR.Animation.Lottie;

/// <summary>
/// A Lottie animation (<see cref="DrawingLottie"/>) as a session element, fitted into a destination
/// rectangle (<see cref="DrawingLottieAspect"/>) and PLAYED AS A FUNCTION OF THE SESSION'S TIME by its
/// <see cref="LottiePlayOptions"/> - live, in exports, inside masks; the same time always draws the
/// same frame. As a <see cref="DrawingShape"/> it takes part in everything elements do: transform,
/// opacity (the whole drawn animation fades as one group, as every element does), time windows,
/// groups, the camera, masks, effects and blend modes. Its image layers draw the pictures handed over
/// per asset id (<see cref="SetImage"/>; images embedded in the document are used when none is
/// handed over). Drawn on a canvas outside a session it shows the frame at session time 0.
/// Several shapes may share one document.
/// </summary>
public sealed class DrawingLottieShape : DrawingShape
{
    private readonly object _locker = new object();
    private readonly Dictionary<string, ImageSource> _images = new Dictionary<string, ImageSource>(StringComparer.Ordinal);
    private LottiePlayOptions _options;
    private (double Start, double End) _range;

    /// <summary>Creates the element.</summary>
    /// <param name="lottie">The document; the shape refers to it (keep it alive while the shape is drawn).</param>
    /// <param name="destination">Where the document is fitted, calibrated units.</param>
    /// <param name="aspect">How it is fitted; <see cref="DrawingLottieAspect.Meet"/> by default.</param>
    /// <param name="options">How it plays; <c>null</c> for the defaults (looping the whole document from session time 0).</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="lottie"/> is null.</exception>
    /// <exception cref="ArgumentOutOfRangeException">Thrown when the destination is not finite or negative, or the aspect is not defined.</exception>
    /// <exception cref="ArgumentException">Thrown when the options' range names an unknown marker or holds no frames.</exception>
    public DrawingLottieShape(DrawingLottie lottie, RectangleF destination, DrawingLottieAspect aspect = DrawingLottieAspect.Meet,
        LottiePlayOptions options = null)
        : base(1f, (Color?)null)
    {
        Lottie = lottie ?? throw new ArgumentNullException(nameof(lottie));
        if (!float.IsFinite(destination.X) || !float.IsFinite(destination.Y) || !float.IsFinite(destination.Width)
            || !float.IsFinite(destination.Height) || destination.Width < 0f || destination.Height < 0f)
        {
            throw new ArgumentOutOfRangeException(nameof(destination));
        }
        if (!Enum.IsDefined(aspect)) { throw new ArgumentOutOfRangeException(nameof(aspect)); }
        Destination = destination;
        Aspect = aspect;
        _options = (options ?? new LottiePlayOptions()).Clone();
        _range = lottie.ResolveRange(_options.Range);
        //Its picture is a function of the session's time: the renderer's caches compare its frame
        MarkChanged();
    }

    /// <summary>The document.</summary>
    public DrawingLottie Lottie { get; }

    /// <summary>The rectangle the document is fitted into, calibrated units.</summary>
    public RectangleF Destination { get; }

    /// <summary>How the document is fitted.</summary>
    public DrawingLottieAspect Aspect { get; }

    /// <summary>A copy of the play options.</summary>
    public LottiePlayOptions PlayOptions
    {
        get
        {
            lock (_locker) { return _options.Clone(); }
        }
    }

    /// <summary>The frames that play, (start, end) with the end exclusive.</summary>
    public (double Start, double End) Range
    {
        get
        {
            lock (_locker) { return _range; }
        }
    }

    /// <summary>
    /// Changes how the animation plays - to seek, to change the speed or the range from a given moment
    /// (compute the new <see cref="LottiePlayOptions.BeginTime"/> or
    /// <see cref="LottiePlayOptions.StartOffset"/> from the session time you are at). An unknown marker
    /// or an empty range throws and changes nothing.
    /// </summary>
    /// <param name="options">The new options (copied); <c>null</c> for the defaults.</param>
    /// <exception cref="ArgumentException">Thrown when the range names an unknown marker or holds no frames.</exception>
    public void SetPlayOptions(LottiePlayOptions options)
    {
        LottiePlayOptions copy = (options ?? new LottiePlayOptions()).Clone();
        (double, double) range = Lottie.ResolveRange(copy.Range);
        lock (_locker)
        {
            _options = copy;
            _range = range;
        }
        MarkChanged();
    }

    /// <summary>The transform from document coordinates to calibrated units (the fit).</summary>
    public Matrix3x2 ContentTransform
    {
        get
        {
            Fit(out double sx, out double sy, out double tx, out double ty);
            return new Matrix3x2((float)sx, 0f, 0f, (float)sy, (float)tx, (float)ty);
        }
    }

    //The fit: document coordinates scaled by (sx, sy), then moved by (tx, ty)
    private void Fit(out double sx, out double sy, out double tx, out double ty)
    {
        double w = Lottie.Width, h = Lottie.Height;
        double x = Destination.X, y = Destination.Y, dw = Destination.Width, dh = Destination.Height;
        sx = sy = 1d;
        tx = x;
        ty = y;
        if (!(w > 0d && h > 0d)) { return; }
        switch (Aspect)
        {
            case DrawingLottieAspect.None:
                return;
            case DrawingLottieAspect.Stretch:
                sx = dw / w;
                sy = dh / h;
                return;
            default:
            {
                double s = Aspect == DrawingLottieAspect.Meet ? Math.Min(dw / w, dh / h) : Math.Max(dw / w, dh / h);
                sx = sy = s;
                tx = x + ((dw - (w * s)) / 2d);
                ty = y + ((dh - (h * s)) / 2d);
                return;
            }
        }
    }

    /// <summary>Where the document's box lands, calibrated units (for <see cref="DrawingLottieAspect.Slice"/> it overhangs the destination).</summary>
    public RectangleF ContentBounds
    {
        get
        {
            Fit(out double sx, out double sy, out double tx, out double ty);
            return new RectangleF((float)tx, (float)ty, (float)(Lottie.Width * sx), (float)(Lottie.Height * sy));
        }
    }

    /// <summary>The Lottie frame shown at a session time.</summary>
    /// <param name="time">The session time, seconds.</param>
    /// <returns>The frame.</returns>
    public double GetFrameAt(double time)
    {
        lock (_locker) { return _options.FrameIn(_range.Start, _range.End, Lottie.FrameRate, time); }
    }

    /// <summary>True when a <see cref="LottiePlayback.Hold"/> playback has played its range at a session time (it then draws the same frame every time).</summary>
    /// <param name="time">The session time, seconds.</param>
    /// <returns>Whether it has finished.</returns>
    public bool IsFinished(double time)
    {
        lock (_locker) { return _options.FinishedIn(_range.Start, _range.End, Lottie.FrameRate, time); }
    }

    /// <summary>
    /// The session time at which each marker inside the range is first reached, playing forwards from
    /// <see cref="LottiePlayOptions.BeginTime"/> (markers outside the range, or a speed of 0 or less,
    /// give none) - for timing other elements to the animation's markers.
    /// </summary>
    /// <returns>Each marker's name and session time, in document order.</returns>
    public IReadOnlyList<KeyValuePair<string, double>> GetMarkerTimes()
    {
        var times = new List<KeyValuePair<string, double>>();
        lock (_locker)
        {
            foreach (LottieMarker marker in Lottie.Markers)
            {
                if (_options.TimeOfFrame(_range.Start, _range.End, Lottie.FrameRate, marker.Frame) is double t)
                {
                    times.Add(new KeyValuePair<string, double>(marker.Name, t));
                }
            }
        }
        return times;
    }

    /// <summary>
    /// Hands over the picture of an image asset (<see cref="DrawingLottie.Images"/>): its image layers
    /// draw it, fitted, centred, into the asset's authored box. The shape refers to the picture and
    /// never disposes it. <c>null</c> removes it (the layer then draws an embedded picture if the
    /// document has one, otherwise nothing).
    /// </summary>
    /// <param name="assetId">The asset's id.</param>
    /// <param name="source">The picture; or <c>null</c>.</param>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="assetId"/> is null.</exception>
    public void SetImage(string assetId, ImageSource source)
    {
        if (assetId == null) { throw new ArgumentNullException(nameof(assetId)); }
        lock (_locker)
        {
            if (source == null) { _images.Remove(assetId); } else { _images[assetId] = source; }
        }
        MarkChanged();
    }

    /// <summary>The picture handed over for an image asset; <c>null</c> when none was.</summary>
    /// <param name="assetId">The asset's id.</param>
    /// <returns>The picture.</returns>
    public ImageSource GetImage(string assetId)
    {
        if (assetId == null) { return null; }
        lock (_locker) { return _images.TryGetValue(assetId, out ImageSource source) ? source : null; }
    }

    //The picture an image asset draws: the one handed over, else the document's embedded one
    internal ImageSource ResolveImage(string assetId) => GetImage(assetId) ?? Lottie.GetEmbeddedImage(assetId);

    /// <summary>The box the animation is drawn in, calibrated units: the fitted document box (for <see cref="DrawingLottieAspect.Slice"/>, the destination it is clipped to).</summary>
    /// <returns>The bounds.</returns>
    public override RectangleF? GetBounds() => Aspect == DrawingLottieAspect.Slice ? Destination : ContentBounds;

    /// <summary>The drawn box (<see cref="GetBounds"/>) as a rectangle path.</summary>
    /// <returns>The outline.</returns>
    public override PathGeometry GetOutline() => PathGeometry.Rectangle(GetBounds().Value);

    /// <summary>The area the animation covers: its whole drawn box (its own transparency is not looked at).</summary>
    /// <param name="tolerance">Not used.</param>
    /// <returns>One geometry.</returns>
    public override IReadOnlyList<PathGeometry> GetCoverageAreas(float tolerance) => new[] { GetOutline() };

    //The renderer's caches redraw the shape when the frame it shows changes

    //The document's warnings, one line each, for the session's reports
    internal override IReadOnlyList<string> GetDocumentReports()
    {
        var lines = new List<string>();
        foreach (string line in Lottie.GetReport()) { lines.Add("Lottie document: " + line); }
        return lines;
    }
}
