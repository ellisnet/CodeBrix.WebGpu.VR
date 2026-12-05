using System;
using System.Collections.Generic;

namespace CodeBrix.WebGpu.VR.Animation.Svg;

/// <summary>
/// Every element's override from a document's own animations at one time - the result of
/// <see cref="DrawingSvg.EvaluateAnimations"/>. Elements with nothing animated at that time are
/// absent. Elements the document gives no id are listed under the id the loader gave them (it
/// starts with <see cref="DrawingSvg.SyntheticIdPrefix"/>).
/// </summary>
public sealed class DrawingSvgAnimationFrame
{
    private readonly Dictionary<string, DrawingSvgPartOverride> _parts;

    internal DrawingSvgAnimationFrame(double time, Dictionary<string, DrawingSvgPartOverride> parts)
    {
        Time = time;
        _parts = parts;
    }

    /// <summary>The document time the frame was evaluated at, in seconds.</summary>
    public double Time { get; }

    /// <summary>The overrides by element id.</summary>
    public IReadOnlyDictionary<string, DrawingSvgPartOverride> Parts => _parts;

    /// <summary>The override of one element.</summary>
    /// <param name="id">The element id.</param>
    /// <returns>Its override; or <c>null</c> when nothing of it is animated at this time.</returns>
    /// <exception cref="ArgumentNullException">Thrown when <paramref name="id"/> is null.</exception>
    public DrawingSvgPartOverride Get(string id)
    {
        if (id == null) { throw new ArgumentNullException(nameof(id)); }
        return _parts.TryGetValue(id, out DrawingSvgPartOverride o) ? o : null;
    }
}
