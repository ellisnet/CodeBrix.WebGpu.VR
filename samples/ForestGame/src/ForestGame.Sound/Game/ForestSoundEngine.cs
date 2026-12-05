using System;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Sound.Dsp;
using ForestGame.Sound.Manifest;
using ForestGame.Sound.Mixing;
using ForestGame.Sound.Voices;

namespace ForestGame.Sound.Game;

/// <summary>A one-shot sound of the game.</summary>
public enum OneShotSound
{
    /// <summary>The player picked up an animal.</summary>
    PickUp,
    /// <summary>The Avian accepted the animal.</summary>
    HandOver,
    /// <summary>Points scored (see <see cref="ForestSoundEngine.Play"/>).</summary>
    Points,
    /// <summary>The game is won.</summary>
    Win,
    /// <summary>The volume tone.</summary>
    ToneVolume,
    /// <summary>The menu opened.</summary>
    ToneMenuOpen,
    /// <summary>The menu's highlight moved.</summary>
    ToneMenuMove,
    /// <summary>The menu closed (also a restart).</summary>
    ToneMenuClose,
    /// <summary>A menu tap was refused.</summary>
    ToneRefused,
    /// <summary>HOLD TO STRAIGHTEN set a controller's heading.</summary>
    ToneStraightened,
}

/// <summary>
/// The game's sound engine: the WAV assets (<see cref="SoundBank"/>), the voices that play them
/// with the game's rules, and the <see cref="SpatialMixer"/> that spatialises and mixes them into
/// one 48 kHz stereo stream. Its methods only queue commands; <see cref="Render"/> renders (from
/// an audio device's callback through <see cref="Output.AudioOutput"/>, or offline into any
/// buffer).
/// </summary>
public sealed class ForestSoundEngine
{
    private readonly SoundBank _bank;
    private ulong _plays;
    private int _steps;

    /// <summary>An engine over the sounds of <paramref name="bank"/>.</summary>
    /// <param name="bank">The sounds.</param>
    /// <param name="forestBirds">Whether the forest's faint distant birds sound (the game: yes).</param>
    /// <param name="testSource">Makes the source of a test emitter from its variation (null: silent).</param>
    public ForestSoundEngine(SoundBank bank, bool forestBirds = true, Func<Variation, EmitterSource> testSource = null)
    {
        _bank = bank;
        Forest = new ForestLayer(bank, forestBirds);
        Temple = new TempleLayer(bank);
        string[] steps = bank.Manifest.Group("footsteps").FileIds.ToArray();
        Mixer = new SpatialMixer(
            (voice, variation) => voice.Kind switch
            {
                VoiceKind.Animal => new AnimalVoice(bank, voice.Species, false, variation),
                VoiceKind.AnimalHeld => new AnimalVoice(bank, voice.Species, true, variation),
                VoiceKind.Avian => new AvianWingsVoice(bank),
                _ => testSource?.Invoke(variation),
            },
            () => new SamplePlayer(bank.Clip(steps[_steps++ % steps.Length]).Samples),
            new Soundscape(Forest, Temple),
            RearCue.Default);
    }

    /// <summary>The sounds.</summary>
    public SoundBank Bank => _bank;

    /// <summary>Footsteps sounded so far.</summary>
    public int StepsPlayed => _steps;

    /// <summary>The mixer (for statistics and direct use).</summary>
    public SpatialMixer Mixer { get; }

    /// <summary>The forest's background layer.</summary>
    public ForestLayer Forest { get; }

    /// <summary>The temple's background layer.</summary>
    public TempleLayer Temple { get; }

    /// <summary>The playback rates and file ids of the one-shots played so far, in order.</summary>
    public System.Collections.Generic.List<(string Id, float Rate)> PlayLog { get; } = new System.Collections.Generic.List<(string, float)>();

    /// <summary>Renders interleaved stereo into <paramref name="output"/> (applying the commands given so far).</summary>
    /// <param name="output">Interleaved stereo, 48 kHz.</param>
    public void Render(Span<float> output) => Mixer.Render(output);

    /// <summary>Renders <paramref name="frames"/> frames into a new buffer (offline, no device).</summary>
    /// <param name="frames">Frames.</param>
    /// <returns>Interleaved stereo.</returns>
    public float[] RenderFrames(int frames)
    {
        var buffer = new float[frames * 2];
        Mixer.Render(buffer);
        return buffer;
    }

    /// <summary>Sets the listener's head pose.</summary>
    /// <param name="head">The head, world.</param>
    public void SetListenerPose(in Pose head) => Mixer.SetListenerPose(head);

    /// <summary>Creates a positional emitter.</summary>
    /// <param name="voice">Its voice.</param>
    /// <param name="position">Where, world.</param>
    /// <param name="variation">The individual.</param>
    /// <returns>The emitter.</returns>
    public uint CreateEmitter(EmitterVoice voice, Vector3 position, Variation variation) => Mixer.CreateEmitter(voice, position, variation);

    /// <summary>
    /// Plays a one-shot. Each play draws its pitch shift exactly as the Rust engine does: its n-th
    /// play has the seed n x 0x2545F4914F6CDD1D and the interface sounds (not the tones) are
    /// transposed by the first number that seed gives, within the manifest's range.
    /// </summary>
    /// <param name="sound">The sound.</param>
    /// <param name="placement">In the head or at a place.</param>
    /// <param name="points">For <see cref="OneShotSound.Points"/>: the points scored.</param>
    public void Play(OneShotSound sound, SoundPlacement placement, uint points = 0)
    {
        _plays++;
        ulong seed = unchecked(_plays * 0x2545_F491_4F6C_DD1DUL);
        string id = sound switch
        {
            OneShotSound.PickUp => "pick-up",
            OneShotSound.HandOver => "hand-over",
            OneShotSound.Points => PointsFile(points),
            OneShotSound.Win => "win",
            OneShotSound.ToneVolume => "tone-volume",
            OneShotSound.ToneMenuOpen => "tone-menu-open",
            OneShotSound.ToneMenuMove => "tone-menu-move",
            OneShotSound.ToneMenuClose => "tone-menu-close",
            OneShotSound.ToneRefused => "tone-refused",
            _ => "tone-straightened",
        };
        float rate = 1f;
        if (sound is OneShotSound.PickUp or OneShotSound.HandOver or OneShotSound.Points or OneShotSound.Win)
        {
            var rng = new AudioRng(seed);
            UniformRange r = _bank.Rules.InterfaceTranspose;
            rate = DspMath.Semitones(rng.Range(r.Lo, r.Hi));
        }
        PlayLog.Add((id, rate));
        Mixer.Play(new SamplePlayer(_bank.Clip(id).Samples, rate), placement);
    }

    private string PointsFile(uint points)
    {
        var files = _bank.Manifest.Group("interface-points").FileIds;
        string exact = $"points-{points:00}";
        if (files.Contains(exact))
        {
            return exact;
        }
        return files.OrderBy(f => Math.Abs(int.Parse(f.Substring(7), System.Globalization.CultureInfo.InvariantCulture) - (int)points)).First();
    }

    /// <summary>The one-shot a game cue plays (null: the cue makes no sound).</summary>
    /// <param name="cue">The cue.</param>
    /// <returns>The sound, or null.</returns>
    public static OneShotSound? SoundOf(CueKind cue) => cue switch
    {
        CueKind.PickUp => OneShotSound.PickUp,
        CueKind.HandOver => OneShotSound.HandOver,
        CueKind.Points => OneShotSound.Points,
        CueKind.Win => OneShotSound.Win,
        CueKind.Volume => OneShotSound.ToneVolume,
        CueKind.MenuOpen => OneShotSound.ToneMenuOpen,
        CueKind.MenuMove => OneShotSound.ToneMenuMove,
        CueKind.MenuClose or CueKind.Restart => OneShotSound.ToneMenuClose,
        CueKind.Refused => OneShotSound.ToneRefused,
        CueKind.Straightened => OneShotSound.ToneStraightened,
        _ => null,
    };
}
