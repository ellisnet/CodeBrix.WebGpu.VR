using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;
using ForestGame.Sound.Dsp;

namespace ForestGame.Sound.Mixing;

/// <summary>A volume control of the mixer.</summary>
public enum Bus
{
    /// <summary>Everything (after the mix, before the limiter).</summary>
    Master,
    /// <summary>The background soundscape.</summary>
    Ambience,
    /// <summary>Emitters, one-shots and footsteps.</summary>
    Effects,
}

/// <summary>The background soundscape.</summary>
public enum AmbienceKind
{
    /// <summary>No background sound and no room reverberation.</summary>
    Silent,
    /// <summary>Wind in the trees and faint distant birds; a short outdoor reverberation.</summary>
    Forest,
    /// <summary>The temple's drone and rare soft bells; a long, calm reverberation.</summary>
    Temple,
}

/// <summary>What kind of voice an emitter has.</summary>
public enum VoiceKind
{
    /// <summary>An animal waiting to be found: calls at irregular intervals.</summary>
    Animal,
    /// <summary>The same animal while carried: calmer calls (switching keeps the individual).</summary>
    AnimalHeld,
    /// <summary>The Avian's wing beats, locked to the wing phase the game gives.</summary>
    Avian,
    /// <summary>A test signal (the reference scenes' pink-noise emitter, or any raw signal a test supplies).</summary>
    Test,
}

/// <summary>An emitter's voice.</summary>
/// <param name="Kind">The kind of voice.</param>
/// <param name="Species">The animal's species (animal voices only).</param>
public readonly record struct EmitterVoice(VoiceKind Kind, Species Species)
{
    /// <summary>An animal waiting to be found.</summary>
    /// <param name="s">The species.</param>
    /// <returns>The voice.</returns>
    public static EmitterVoice Animal(Species s) => new EmitterVoice(VoiceKind.Animal, s);

    /// <summary>A carried animal.</summary>
    /// <param name="s">The species.</param>
    /// <returns>The voice.</returns>
    public static EmitterVoice AnimalHeld(Species s) => new EmitterVoice(VoiceKind.AnimalHeld, s);

    /// <summary>The Avian.</summary>
    public static EmitterVoice Avian => new EmitterVoice(VoiceKind.Avian, default);

    /// <summary>A test signal.</summary>
    public static EmitterVoice Test => new EmitterVoice(VoiceKind.Test, default);

    /// <summary>Whether this is an animal voice (calling or held).</summary>
    public bool IsAnimal => Kind == VoiceKind.Animal || Kind == VoiceKind.AnimalHeld;
}

/// <summary>
/// Per-individual variation, so that two animals of one species do not sound identical (the Rust
/// engine's <c>Variation</c>).
/// </summary>
/// <param name="Seed">Seed of the voice's random choices.</param>
/// <param name="PitchSemitones">Pitch offset in semitones.</param>
/// <param name="Tempo">Tempo factor (1: the species' normal pace).</param>
/// <param name="LevelDb">Level offset, dB.</param>
public readonly record struct Variation(ulong Seed, float PitchSemitones, float Tempo, float LevelDb)
{
    /// <summary>No variation: seed 0, normal pitch, tempo and level.</summary>
    public static Variation None => new Variation(0, 0f, 1f, 0f);

    /// <summary>
    /// A natural spread derived from <paramref name="seed"/>, exactly as the Rust engine draws it:
    /// pitch within +-1.5 semitones, tempo within 0.85..1.15, level within +-1.5 dB.
    /// </summary>
    /// <param name="seed">The seed (the game uses the thing id).</param>
    /// <returns>The variation.</returns>
    public static Variation FromSeed(ulong seed)
    {
        var rng = new AudioRng(seed ^ 0x0005_EEDF_0A11UL);
        float pitch = rng.Range(-1.5f, 1.5f);
        float tempo = rng.Range(0.85f, 1.15f);
        float level = rng.Range(-1.5f, 1.5f);
        return new Variation(seed, pitch, tempo, level);
    }
}

/// <summary>Where a one-shot sound plays: fixed to the head (panned), or at a point in the world.</summary>
/// <param name="IsHeadLocked">True: head-locked, not spatialised.</param>
/// <param name="Pan">Head-locked: -1 fully left, 0 centred, 1 fully right (equal-power).</param>
/// <param name="Position">At a point: where, world.</param>
public readonly record struct SoundPlacement(bool IsHeadLocked, float Pan, Vector3 Position)
{
    /// <summary>Head-locked and centred.</summary>
    public static SoundPlacement Centre => new SoundPlacement(true, 0f, default);

    /// <summary>Head-locked with a pan.</summary>
    /// <param name="pan">-1 to 1.</param>
    /// <returns>The placement.</returns>
    public static SoundPlacement HeadLocked(float pan) => new SoundPlacement(true, pan, default);

    /// <summary>At a point in the world, spatialised like an emitter.</summary>
    /// <param name="position">World position.</param>
    /// <returns>The placement.</returns>
    public static SoundPlacement At(Vector3 position) => new SoundPlacement(false, 0f, position);
}

/// <summary>A source of mono sound for an emitter.</summary>
public abstract class EmitterSource
{
    /// <summary>Renders mono into <paramref name="output"/> (overwriting).</summary>
    /// <param name="output">The block.</param>
    public abstract void Render(System.Span<float> output);

    /// <summary>An animal voice switches between calling and held, keeping the individual.</summary>
    /// <param name="held">Whether carried.</param>
    public virtual void SetHeld(bool held)
    {
    }

    /// <summary>The emitter's intensity, 0 to 1.</summary>
    /// <param name="value">0 to 1.</param>
    public virtual void SetIntensity(float value)
    {
    }

    /// <summary>The Avian's wing phase (cycles, 0 at the top of the stroke) and beat rate.</summary>
    /// <param name="phase">0 to 1.</param>
    /// <param name="beatsPerSecond">Beats per second.</param>
    public virtual void SetWing(float phase, float beatsPerSecond)
    {
    }
}

/// <summary>A source of mono sound for a one-shot: it plays once and ends.</summary>
public abstract class ShotSource
{
    /// <summary>Renders and adds mono to <paramref name="output"/>.</summary>
    /// <param name="output">The block.</param>
    public abstract void RenderAdd(System.Span<float> output);

    /// <summary>Whether anything is still to sound.</summary>
    public abstract bool Busy { get; }
}

/// <summary>The listener's head pose in world coordinates (+X right, +Y up, -Z forward).</summary>
/// <param name="Pose">Position of the centre of the head and its orientation (head to world).</param>
public readonly record struct ListenerPose(Pose Pose)
{
    /// <summary>At the origin, looking down -Z.</summary>
    public static ListenerPose Identity => new ListenerPose(Pose.Identity);
}
