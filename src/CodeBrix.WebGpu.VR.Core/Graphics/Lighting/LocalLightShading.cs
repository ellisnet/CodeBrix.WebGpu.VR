using System;
using System.Collections.Generic;
using System.Numerics;

namespace CodeBrix.WebGpu.VR.Graphics.Lighting;

/// <summary>
/// The shader's local-light curves on the CPU and the choice of the lights a view shades (the WebPlatform graphics
/// crate's local_lights.rs). Host-tested; allocation-free.
/// </summary>
internal static class LocalLightShading
{
    /// <summary>The distance below which a local light no longer brightens (the inverse square would grow without bound at the light itself): 1 cm.</summary>
    private const float MinDistance = 0.01f;

    /// <summary>The shader's distance curve, with the range given as its inverse (0 = infinite).</summary>
    /// <param name="distance">The distance.</param>
    /// <param name="inverseRange">1 / range, 0 for an infinite range.</param>
    /// <returns>The factor.</returns>
    public static float FalloffFactor(float distance, float inverseRange)
    {
        float x = distance * inverseRange;
        float x2 = x * x;
        float window = Math.Clamp(1f - (x2 * x2), 0f, 1f);
        float d = MathF.Max(distance, MinDistance);
        return window * window / (d * d);
    }

    /// <summary>The shader's cone curve on cosines: 1 at or inside the inner cone, 0 at or outside the outer one, a smooth step between (a hard step where the two are equal).</summary>
    /// <param name="cosine">The cosine of the angle from the axis.</param>
    /// <param name="cosInner">The cosine of the inner angle.</param>
    /// <param name="cosOuter">The cosine of the outer angle.</param>
    /// <returns>The factor.</returns>
    public static float ConeFactor(float cosine, float cosInner, float cosOuter)
    {
        float t = Math.Clamp((cosine - cosOuter) / MathF.Max(cosInner - cosOuter, 1e-4f), 0f, 1f);
        return t * t * (3f - (2f * t));
    }

    /// <summary>
    /// The local lights the renderer shades for a view, at most <paramref name="chosen" />'s length, as indices into
    /// <paramref name="lights" />, most important first: every light that is lit (<see cref="LocalLight.IsLit" />) and
    /// whose reach (the sphere of its range) is not entirely outside <paramref name="view" />, ordered by
    /// <see cref="LocalLight.Importance" /> (equal importance keeps the list order). No allocation.
    /// </summary>
    /// <param name="lights">The lights (null entries are skipped).</param>
    /// <param name="cameraPosition">The camera position.</param>
    /// <param name="view">The view volume.</param>
    /// <param name="chosen">Receives the chosen indices; its length is the limit.</param>
    /// <param name="importance">Scratch space at least as long as <paramref name="chosen" />.</param>
    /// <returns>How many were chosen.</returns>
    public static int Select(IReadOnlyList<LocalLight> lights, Vector3 cameraPosition, CullVolume view, Span<int> chosen, Span<float> importance)
    {
        int limit = chosen.Length;
        int count = 0;
        if (lights == null || limit == 0) return 0;
        for (int index = 0; index < lights.Count; index++)
        {
            LocalLight light = lights[index];
            if (light == null || !light.IsLit || !view.IntersectsSphere(light.Position, light.Range)) continue;
            float value = light.Importance(cameraPosition);

            // A stable descending insertion: after every light of equal or higher importance already kept.
            int at = count;
            while (at > 0 && importance[at - 1] < value) at--;
            if (at >= limit) continue;
            int last = Math.Min(count, limit - 1);
            for (int move = last; move > at; move--)
            {
                chosen[move] = chosen[move - 1];
                importance[move] = importance[move - 1];
            }

            chosen[at] = index;
            importance[at] = value;
            if (count < limit) count++;
        }

        return count;
    }
}
