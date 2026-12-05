using System;
using ForestGame.Sound.Dsp;

namespace ForestGame.Sound.Mixing;

/// <summary>One background soundscape (the forest's or the temple's).</summary>
public abstract class AmbienceLayer
{
    /// <summary>Renders the layer at <paramref name="gain"/>, adding to the ears and the reverberation send.</summary>
    /// <param name="gain">The layer's cross-fade gain.</param>
    /// <param name="left">Left ear (added to).</param>
    /// <param name="right">Right ear (added to).</param>
    /// <param name="send">Reverberation send (added to).</param>
    public abstract void Render(float gain, Span<float> left, Span<float> right, Span<float> send);
}

/// <summary>
/// The two background soundscapes and their cross-fade (the Rust engine's <c>Soundscape</c>):
/// each layer's gain approaches 1 (the chosen one) or 0 with a 0.7 s time constant, advanced per
/// block; a layer renders while its gain is above 1e-4 or it is the chosen one.
/// </summary>
public sealed class Soundscape
{
    private readonly AmbienceLayer _forest;
    private readonly AmbienceLayer _temple;
    private Smoothed _forestGain = Smoothed.Create(0f, 0.7f);
    private Smoothed _templeGain = Smoothed.Create(0f, 0.7f);

    /// <summary>A soundscape over two layers (either may be null: silent).</summary>
    /// <param name="forest">The forest's layer.</param>
    /// <param name="temple">The temple's layer.</param>
    public Soundscape(AmbienceLayer forest, AmbienceLayer temple)
    {
        _forest = forest;
        _temple = temple;
    }

    /// <summary>Chooses the soundscape (cross-fades).</summary>
    /// <param name="a">The ambience.</param>
    public void Set(AmbienceKind a)
    {
        _forestGain.Target = a == AmbienceKind.Forest ? 1f : 0f;
        _templeGain.Target = a == AmbienceKind.Temple ? 1f : 0f;
    }

    /// <summary>How many layers are sounding.</summary>
    public int Layers => (_forestGain.Value > 1e-4f ? 1 : 0) + (_templeGain.Value > 1e-4f ? 1 : 0);

    /// <summary>Renders one block.</summary>
    /// <param name="gain">An overall gain (the mixer gives 1).</param>
    /// <param name="left">Left ear (added to).</param>
    /// <param name="right">Right ear (added to).</param>
    /// <param name="send">Reverberation send (added to).</param>
    public void Render(float gain, Span<float> left, Span<float> right, Span<float> send)
    {
        int n = left.Length;
        float fg = _forestGain.Advance(n);
        float tg = _templeGain.Advance(n);
        if (fg > 1e-4f || _forestGain.Target > 0f)
        {
            _forest?.Render(fg * gain, left, right, send);
        }
        if (tg > 1e-4f || _templeGain.Target > 0f)
        {
            _temple?.Render(tg * gain, left, right, send);
        }
    }
}
