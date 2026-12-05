using System;
using CodeBrix.WebGpu.VR.Animation.Formations;
using CodeBrix.WebGpu.VR.Animation.Strokes;

namespace CodeBrix.WebGpu.VR.Animation.Painting;

/// <summary>
/// The order a <see cref="PaintingStage"/>'s strokes are painted in: each stroke gets a KEY, smaller
/// first (ties keep the records' order); a key that is NaN or infinite drops the stroke.
/// </summary>
public sealed class StrokeOrder
{
    private StrokeOrder(StrokeOrderKind kind, IArrivalOrder arrivalOrder, Func<BrushStrokeRecord, float> key)
    {
        Kind = kind;
        ArrivalOrder = arrivalOrder;
        KeyFunction = key;
    }

    /// <summary>As given (the records' order). The default.</summary>
    public static StrokeOrder AsGiven { get; } = new StrokeOrder(StrokeOrderKind.AsGiven, null, null);

    /// <summary>By the stroke's own colour, darkest (Oklab L) first: a painter's dark-to-light build-up.</summary>
    public static StrokeOrder DarkToLight { get; } = new StrokeOrder(StrokeOrderKind.DarkToLight, null, null);

    /// <summary>By the stroke's own colour, lightest (Oklab L) first.</summary>
    public static StrokeOrder LightToDark { get; } = new StrokeOrder(StrokeOrderKind.LightToDark, null, null);

    /// <summary>
    /// By position: any formation arrival order (random, centre-out, directional sweep, heap, your
    /// own), prepared over the box of the stage's stroke centres (grown by half a unit) with the
    /// schedule's seed, keyed at each stroke's centre. The order keeps what it prepares, so use one
    /// instance for one stage.
    /// </summary>
    /// <param name="order">The arrival order.</param>
    /// <returns>The stroke order.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="order"/> is null.</exception>
    public static StrokeOrder Positional(IArrivalOrder order)
        => new StrokeOrder(StrokeOrderKind.Positional, order ?? throw new ArgumentNullException(nameof(order)), null);

    /// <summary>Your own key per record (smaller first; NaN or infinity drops the stroke).</summary>
    /// <param name="key">The key function.</param>
    /// <returns>The stroke order.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="key"/> is null.</exception>
    public static StrokeOrder Key(Func<BrushStrokeRecord, float> key)
        => new StrokeOrder(StrokeOrderKind.Key, null, key ?? throw new ArgumentNullException(nameof(key)));

    /// <summary>What the order ranks by.</summary>
    public StrokeOrderKind Kind { get; }

    /// <summary>A positional order's arrival order (<c>null</c> otherwise).</summary>
    public IArrivalOrder ArrivalOrder { get; }

    /// <summary>A key order's function (<c>null</c> otherwise).</summary>
    public Func<BrushStrokeRecord, float> KeyFunction { get; }
}
