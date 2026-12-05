using System;
using CodeBrix.Audio.Wave;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Game;

namespace ForestGame.Sound.Output;

/// <summary>
/// The engine's stereo stream as a CodeBrix.Audio <see cref="ISampleProvider"/> (48 kHz, two
/// channels, 32-bit float; endless), so that anything in CodeBrix.Audio that plays or writes a
/// sample provider can take it.
/// </summary>
public sealed class MixerSampleProvider : ISampleProvider
{
    private readonly ForestSoundEngine _engine;

    /// <summary>The stream of <paramref name="engine"/>.</summary>
    /// <param name="engine">The engine.</param>
    public MixerSampleProvider(ForestSoundEngine engine)
    {
        _engine = engine;
    }

    /// <inheritdoc />
    public WaveFormat WaveFormat { get; } = WaveFormat.CreateIeeeFloatWaveFormat(DspMath.SampleRate, 2);

    /// <inheritdoc />
    public int Read(Span<float> buffer)
    {
        int whole = buffer.Length / 2 * 2;
        _engine.Render(buffer.Slice(0, whole));
        return whole;
    }
}

/// <summary>Writes rendered sound to WAV files with CodeBrix.Audio's writer.</summary>
public static class WavFiles
{
    /// <summary>Writes interleaved float samples as a 32-bit float WAV file.</summary>
    /// <param name="path">The file.</param>
    /// <param name="samples">Interleaved samples.</param>
    /// <param name="channels">Channels.</param>
    /// <param name="sampleRate">Frames per second.</param>
    public static void WriteFloat(string path, float[] samples, int channels, int sampleRate = DspMath.SampleRate)
    {
        using var writer = new WaveFileWriter(path, WaveFormat.CreateIeeeFloatWaveFormat(sampleRate, channels));
        writer.WriteSamples(samples, 0, samples.Length);
    }
}
