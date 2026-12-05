using System;
using System.Collections.Generic;
using CodeBrix.Imaging;

namespace CodeBrix.WebGpu.VR.Animation.Water;

/// <summary>
/// A RIPPLE FIELD: the water's height and slope over a rectangle at any session time, FROM A
/// FORMULA - drops (and rain) making rings that spread and fade, over an optional swell, inside a
/// rectangle whose edges can reflect them. Nothing is simulated step by step and nothing is
/// remembered between calls, so a time shows the same water whether it is played to or sought to,
/// and frames may be drawn in any order. IMMUTABLE: <see cref="WithDrop"/>, <see cref="WithDrops"/>,
/// <see cref="WithRain"/> and <see cref="WithSwell"/> return new fields (sharing the drop list's
/// unchanged part is not promised; each is cheap).
/// <para>
/// ONE DROP, at age <c>a</c> (seconds since it landed) and distance <c>r</c> from its centre: the
/// front is at <c>R = speed a</c>; with <c>u = r - R</c>, <c>lambda = wavelength x size</c>,
/// <c>w = rings x lambda / 2</c>, <c>h = strength x height x e^(-a / decay) x ease(a) x S(r) x E(u) x
/// sin(2 pi u / lambda)</c>, where <c>S(r) = 1 / sqrt(1 + r / lambda)</c> (the 2D spreading),
/// <c>E(u) = exp(-(u / w)^2)</c> behind the front and <c>exp(-(u / (lambda / 4))^2)</c> ahead of it,
/// and <c>ease(a) = smoothstep(0, lambda / speed, a)</c> (a ring appears over one period). A drop
/// counts for <see cref="DropLife"/> seconds from the moment it lands.
/// </para>
/// <para>
/// The SWELL (optional) is summed under the drops. WALLS (option): each drop also sounds from its
/// mirror images across the place's edges (3 x 3 sources) - a rectangular pool's first bounce,
/// exactly. RAIN (optional): <see cref="RippleRain"/>. The height, slope and focus queries are the
/// same single-precision arithmetic the per-pixel water uses.
/// </para>
/// <para>
/// LIMITS: formula rings, not a simulation - rings pass through each other (a linear sum), do not
/// meet shapes or masks (only the place's walls, first bounce), make no splashes; at most
/// <see cref="MaxLiveDrops"/> drops count at a time (the strongest at that time).
/// </para>
/// </summary>
public sealed class RippleField
{
    /// <summary>The most drops that count at one time (given ones and rain together); beyond it the weakest at that time are left out.</summary>
    public const int MaxLiveDrops = 256;

    private readonly RippleOptions _options;
    private readonly RippleDrop[] _drops;
    private readonly RippleRain _rain;

    /// <summary>A still field over <paramref name="place"/> (calibrated units) with no drops.</summary>
    /// <param name="place">The rectangle the field covers (and whose edges reflect with walls).</param>
    /// <param name="options">How the rings look and move; or <c>null</c> for the defaults. Copied.</param>
    /// <exception cref="ArgumentException">Thrown when the place is empty or not finite, or an option is out of range (the message says which).</exception>
    public RippleField(RectangleF place, RippleOptions options = null)
    {
        if (!IsUsablePlace(place)) { throw new ArgumentException("A ripple field's place must be a finite rectangle with an area.", nameof(place)); }
        RippleOptions copy = (options ?? new RippleOptions()).Clone();
        copy.Validate();
        Place = place;
        _options = copy;
        _drops = Array.Empty<RippleDrop>();
    }

    private RippleField(RippleField other, RippleDrop[] drops, RippleRain rain, RippleSwell swell)
    {
        Place = other.Place;
        _options = other._options;
        _drops = drops;
        _rain = rain;
        Swell = swell;
    }

    /// <summary>The rectangle the field covers (and whose edges reflect with walls), calibrated units.</summary>
    public RectangleF Place { get; }

    /// <summary>A copy of how the rings look and move.</summary>
    public RippleOptions Options => _options.Clone();

    /// <summary>The given drops, sorted by time (rain's drops are not in it: see <see cref="LiveDrops"/>).</summary>
    public IReadOnlyList<RippleDrop> Drops => _drops;

    /// <summary>A copy of the rain; or <c>null</c>.</summary>
    public RippleRain Rain => _rain?.Clone();

    /// <summary>The swell; or <c>null</c>.</summary>
    public RippleSwell Swell { get; }

    /// <summary>Seconds a drop counts after it lands: <c>decay x ln(100)</c> (then its rings are under 1 % and it is skipped).</summary>
    public double DropLife => _options.Decay * Math.Log(100.0);

    /// <summary>The field with these drops ADDED to the ones it has (kept sorted by time; drops at the same time keep their order).</summary>
    /// <param name="drops">The drops to add.</param>
    /// <returns>The new field.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="drops"/> is null.</exception>
    /// <exception cref="ArgumentException">Thrown with a message naming the first drop that is wrong.</exception>
    public RippleField WithDrops(IEnumerable<RippleDrop> drops)
    {
        if (drops == null) { throw new ArgumentNullException(nameof(drops)); }
        var all = new List<RippleDrop>(_drops);
        int i = 0;
        foreach (RippleDrop d in drops)
        {
            string problem = d.Validate();
            if (problem != null) { throw new ArgumentException($"Drop {i}: {problem}", nameof(drops)); }
            all.Add(d);
            i++;
        }
        //A stable sort by time (the reference's total order on the times)
        var keyed = new (double Time, int Index)[all.Count];
        for (int k = 0; k < keyed.Length; k++) { keyed[k] = (all[k].Time, k); }
        Array.Sort(keyed, (a, b) =>
        {
            int c = a.Time.CompareTo(b.Time);
            return c != 0 ? c : a.Index.CompareTo(b.Index);
        });
        var sorted = new RippleDrop[all.Count];
        for (int k = 0; k < sorted.Length; k++) { sorted[k] = all[keyed[k].Index]; }
        return new RippleField(this, sorted, _rain, Swell);
    }

    /// <summary>The field with one more drop (a click's place and time, for example).</summary>
    /// <param name="drop">The drop.</param>
    /// <returns>The new field.</returns>
    /// <exception cref="ArgumentException">Thrown when the drop is unusable (the message says what is wrong).</exception>
    public RippleField WithDrop(RippleDrop drop) => WithDrops(new[] { drop });

    /// <summary>The field with rain (replacing any it had; copied).</summary>
    /// <param name="rain">The rain; or <c>null</c> for none.</param>
    /// <returns>The new field.</returns>
    /// <exception cref="ArgumentException">Thrown when the rain is unusable (the message says what to change).</exception>
    public RippleField WithRain(RippleRain rain)
    {
        RippleRain copy = rain?.Clone();
        copy?.Validate();
        return new RippleField(this, _drops, copy, Swell);
    }

    /// <summary>The field with a swell under the drops (replacing any it had).</summary>
    /// <param name="swell">The swell; or <c>null</c> for none.</param>
    /// <returns>The new field.</returns>
    public RippleField WithSwell(RippleSwell swell) => new RippleField(this, _drops, _rain, swell);

    /// <summary>
    /// The radius of a drop's ring FRONT at a time, <c>speed x age</c>; <c>null</c> before it lands and
    /// after <see cref="DropLife"/>. The front is the centre of the ring's wave packet: the strongest
    /// trough is a quarter wavelength inside it, the leading crest about 0.15 wavelength outside it.
    /// </summary>
    /// <param name="drop">The drop.</param>
    /// <param name="seconds">The session time.</param>
    /// <returns>The radius, calibrated units; or <c>null</c>.</returns>
    public float? RingRadius(RippleDrop drop, double seconds)
    {
        double age = seconds - drop.Time;
        if (!(age >= 0.0 && age < DropLife)) { return null; }
        return (float)(_options.Speed * age);
    }

    /// <summary>The water's height at a point and session time, calibrated units.</summary>
    /// <param name="x">The point's x, calibrated units.</param>
    /// <param name="y">The point's y.</param>
    /// <param name="seconds">The session time.</param>
    /// <returns>The height.</returns>
    public float HeightAt(float x, float y, double seconds) => Pack(seconds).Evaluate(x, y).Height;

    /// <summary>The water's slope (dh/dx, dh/dy) at a point and session time - analytic.</summary>
    /// <param name="x">The point's x, calibrated units.</param>
    /// <param name="y">The point's y.</param>
    /// <param name="seconds">The session time.</param>
    /// <returns>The slope.</returns>
    public PointF SlopeAt(float x, float y, double seconds)
    {
        RippleSample s = Pack(seconds).Evaluate(x, y);
        return new PointF(s.SlopeX, s.SlopeY);
    }

    /// <summary>
    /// The water's Laplacian at a point and session time (where light focuses: negative on the crests,
    /// positive in the troughs). Analytic and exact for each ring; within a quarter wavelength of a
    /// young drop's centre the <c>1 / r</c> term is held at <c>r = wavelength / 4</c>.
    /// </summary>
    /// <param name="x">The point's x, calibrated units.</param>
    /// <param name="y">The point's y.</param>
    /// <param name="seconds">The session time.</param>
    /// <returns>The Laplacian.</returns>
    public float FocusAt(float x, float y, double seconds) => Pack(seconds).Evaluate(x, y).Focus;

    /// <summary>
    /// The drops that count at a time - given ones and rain, at most <see cref="MaxLiveDrops"/> (the
    /// strongest then), given drops first by time, then rain by window. A drop counts while
    /// <c>0 &lt;= age &lt; DropLife</c> and its amplitude then is not 0 (at the moment it lands it has none).
    /// </summary>
    /// <param name="seconds">The session time.</param>
    /// <returns>The live drops.</returns>
    public IReadOnlyList<RippleDrop> LiveDrops(double seconds) => SelectLive(seconds, out _);

    //The live drops (capped) and how many the cap left out
    internal List<RippleDrop> SelectLive(double seconds, out int skipped)
    {
        skipped = 0;
        var live = new List<RippleDrop>();
        if (!Double.IsFinite(seconds)) { return live; }
        double life = DropLife;
        int first = PartitionPoint(seconds - life);
        int last = PartitionPoint(seconds);
        for (int i = first; i < last; i++)
        {
            if (Amplitude(_drops[i], seconds) != 0.0) { live.Add(_drops[i]); }
        }
        if (_rain != null)
        {
            var window = new List<RippleDrop>();
            long k0 = (long)Math.Floor(seconds - life), k1 = (long)Math.Floor(seconds);
            for (long k = k0; k <= k1; k++)
            {
                window.Clear();
                _rain.Window(k, Place, window);
                foreach (RippleDrop d in window)
                {
                    double age = seconds - d.Time;
                    if (age >= 0.0 && age < life && Amplitude(d, seconds) != 0.0) { live.Add(d); }
                }
            }
        }
        if (live.Count <= MaxLiveDrops) { return live; }
        skipped = live.Count - MaxLiveDrops;
        var order = new (int Index, double Strength)[live.Count];
        for (int i = 0; i < order.Length; i++) { order[i] = (i, Math.Abs(Amplitude(live[i], seconds))); }
        Array.Sort(order, (a, b) =>
        {
            int c = b.Strength.CompareTo(a.Strength);
            return c != 0 ? c : a.Index.CompareTo(b.Index);
        });
        var keep = new int[MaxLiveDrops];
        for (int i = 0; i < keep.Length; i++) { keep[i] = order[i].Index; }
        Array.Sort(keep);
        var kept = new List<RippleDrop>(MaxLiveDrops);
        foreach (int i in keep) { kept.Add(live[i]); }
        return kept;
    }

    //The number of given drops whose time is at or before t
    private int PartitionPoint(double t)
    {
        int lo = 0, hi = _drops.Length;
        while (lo < hi)
        {
            int mid = (lo + hi) >> 1;
            if (_drops[mid].Time <= t) { lo = mid + 1; }
            else { hi = mid; }
        }
        return lo;
    }

    //A drop's amplitude at a time: strength x height x e^(-age / decay) x ease(age), in double (0 outside its life)
    internal double Amplitude(RippleDrop drop, double seconds)
    {
        double age = seconds - drop.Time;
        if (!(age >= 0.0 && age < DropLife)) { return 0.0; }
        double period = ((double)_options.Wavelength * drop.Size) / _options.Speed;
        double t = Math.Clamp(age / period, 0.0, 1.0);
        double ease = t * t * (3.0 - (2.0 * t));
        return drop.Strength * (double)_options.Height * Math.Exp(-age / _options.Decay) * ease;
    }

    //The field packed for one time: its live drops' records, then its swell's
    internal RippleMath Pack(double seconds)
    {
        List<RippleDrop> live = SelectLive(seconds, out int skipped);
        var records = new List<float>((live.Count * RippleMath.DropFloats) + (RippleSwell.MaxWaves * RippleMath.WaveFloats));
        foreach (RippleDrop d in live)
        {
            double age = seconds - d.Time;
            float lambda = _options.Wavelength * d.Size;
            float front = (float)(_options.Speed * age);
            float width = _options.Rings * lambda * 0.5f;
            records.Add(d.Center.X);
            records.Add(d.Center.Y);
            records.Add(front);
            records.Add((float)Amplitude(d, seconds));
            records.Add(lambda);
            records.Add(width);
            records.Add((float)age);
            records.Add(0f);
        }
        int waves = 0;
        if (Swell != null)
        {
            Swell.AppendRecords(seconds, records);
            waves = Swell.Count;
        }
        return new RippleMath(Place.X, Place.Y, Place.Right, Place.Bottom, records.ToArray(), live.Count, waves, _options.Walls, skipped);
    }

    //A finite rectangle with an area
    internal static bool IsUsablePlace(RectangleF r)
        => Single.IsFinite(r.X) && Single.IsFinite(r.Y) && Single.IsFinite(r.Width) && Single.IsFinite(r.Height) && r.Width > 0f && r.Height > 0f;
}
