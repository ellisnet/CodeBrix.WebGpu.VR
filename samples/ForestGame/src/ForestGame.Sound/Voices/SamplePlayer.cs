using System;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Voices;

/// <summary>
/// Plays a mono sound once at a playback rate and gain (a rate of exactly 1 copies the samples
/// unchanged; any other rate reads them with cubic, Catmull-Rom, interpolation).
/// </summary>
public sealed class SamplePlayer : ShotSource
{
    private readonly float[] _samples;
    private readonly int _channel;
    private readonly int _channels;
    private readonly int _frames;
    private readonly double _rate;
    private readonly float _gain;
    private double _position;

    /// <summary>A player of one channel of interleaved samples.</summary>
    /// <param name="samples">The samples (interleaved when more than one channel).</param>
    /// <param name="rate">Playback rate (1: as recorded; 2^(semitones/12) transposes).</param>
    /// <param name="gain">Linear gain.</param>
    /// <param name="channels">Channels in <paramref name="samples"/>.</param>
    /// <param name="channel">Which channel to play.</param>
    public SamplePlayer(float[] samples, float rate = 1f, float gain = 1f, int channels = 1, int channel = 0)
    {
        _samples = samples;
        _channels = channels;
        _channel = channel;
        _frames = samples.Length / channels;
        _rate = rate;
        _gain = gain;
    }

    /// <summary>The playback rate.</summary>
    public float Rate => (float)_rate;

    /// <summary>The gain.</summary>
    public float Gain => _gain;

    /// <summary>How long the sound lasts at its rate, seconds.</summary>
    public float Seconds => (float)(_frames / _rate / Dsp.DspMath.SR);

    /// <inheritdoc />
    public override bool Busy => _position < _frames;

    private float At(long i) => i >= 0 && i < _frames ? _samples[i * _channels + _channel] : 0f;

    /// <inheritdoc />
    public override void RenderAdd(Span<float> output)
    {
        if (_rate == 1.0)
        {
            long start = (long)_position;
            for (int i = 0; i < output.Length; i++)
            {
                output[i] += At(start + i) * _gain;
            }
            _position = start + output.Length;
            return;
        }
        for (int i = 0; i < output.Length; i++)
        {
            if (_position >= _frames)
            {
                break;
            }
            long k = (long)Math.Floor(_position);
            float t = (float)(_position - k);
            float y0 = At(k - 1), y1 = At(k), y2 = At(k + 1), y3 = At(k + 2);
            float c1 = 0.5f * (y2 - y0);
            float c2 = y0 - 2.5f * y1 + 2f * y2 - 0.5f * y3;
            float c3 = 0.5f * (y3 - y0) + 1.5f * (y1 - y2);
            output[i] += (((c3 * t + c2) * t + c1) * t + y1) * _gain;
            _position += _rate;
        }
    }
}

/// <summary>A mono signal played as an emitter's source, once, then silence (for tests and reference scenes).</summary>
public sealed class RawSource : EmitterSource
{
    private readonly float[] _samples;
    private int _position;

    /// <summary>A source that plays <paramref name="samples"/> from its first sample.</summary>
    /// <param name="samples">Mono samples.</param>
    public RawSource(float[] samples)
    {
        _samples = samples;
    }

    /// <inheritdoc />
    public override void Render(Span<float> output)
    {
        for (int i = 0; i < output.Length; i++)
        {
            output[i] = _position < _samples.Length ? _samples[_position] : 0f;
            _position++;
        }
    }
}
