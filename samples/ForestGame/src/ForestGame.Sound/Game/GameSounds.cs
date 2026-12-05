using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Sound.Mixing;

namespace ForestGame.Sound.Game;

/// <summary>
/// The real sounds of the game (<see cref="ISounds"/>) over a <see cref="ForestSoundEngine"/>
/// (the Rust game's headphone sounds, rule for rule): each sounding animal an emitter with its
/// species' voice (calmer while carried); the engine times the calls itself, so the simulation's
/// call events are not played again; the Avian an emitter whose wing beats follow Her phase;
/// cues map to one-shots (positioned where the game says, else in the head); the hand-over keeps
/// the ambience and the animals quieter for a few seconds; the menu lowers the effects bus.
/// </summary>
public sealed class GameSounds : ISounds
{
    private sealed class Emitter
    {
        public uint Id;
        public Voice Voice;
        public Vector3 Position;
        public bool Held;
        public float Presence;
    }

    private readonly ForestSoundEngine _engine;
    private readonly Dictionary<uint, Emitter> _emitters = new Dictionary<uint, Emitter>();
    private bool _paused;
    private float _footsteps;
    private float _duck;

    /// <summary>Sounds through <paramref name="engine"/>.</summary>
    /// <param name="engine">The engine (played live or rendered offline by its owner).</param>
    public GameSounds(ForestSoundEngine engine)
    {
        _engine = engine;
    }

    /// <summary>The game's own master volume now.</summary>
    public float Volume { get; private set; } = 1f;

    /// <summary>Emitters alive (game side).</summary>
    public int EmitterCount => _emitters.Count;

    /// <inheritdoc />
    public string Name => "positional headphone audio (ForestGame.Sound over CodeBrix.Audio)";

    private static EmitterVoice VoiceOf(Voice voice, bool held)
        => voice.IsWings ? EmitterVoice.Avian : held ? EmitterVoice.AnimalHeld(voice.Species) : EmitterVoice.Animal(voice.Species);

    /// <inheritdoc />
    public void SetListener(in Pose head) => _engine.SetListenerPose(head);

    /// <inheritdoc />
    public void SetEmitter(uint id, Voice voice, Vector3 position)
    {
        if (_emitters.TryGetValue(id, out Emitter e))
        {
            // Moves smaller than a centimetre are not worth a command.
            if (Glam.DistanceSquared(e.Position, position) > 1e-4f)
            {
                _engine.Mixer.SetEmitterPosition(e.Id, position);
                e.Position = position;
            }
            if (e.Voice != voice)
            {
                _engine.Mixer.SetEmitterVoice(e.Id, VoiceOf(voice, e.Held));
                e.Voice = voice;
            }
        }
        else
        {
            uint handle = _engine.CreateEmitter(VoiceOf(voice, false), position, Variation.FromSeed(id));
            _emitters[id] = new Emitter { Id = handle, Voice = voice, Position = position, Held = false, Presence = 0.3f };
        }
    }

    /// <inheritdoc />
    public void RemoveEmitter(uint id)
    {
        if (_emitters.Remove(id, out Emitter e))
        {
            _engine.Mixer.RemoveEmitter(e.Id);
        }
    }

    /// <inheritdoc />
    public void SetIntensity(uint id, float value)
    {
        if (_emitters.TryGetValue(id, out Emitter e) && MathF.Abs(e.Presence - value) > 0.01f)
        {
            e.Presence = value;
            if (_duck <= 0f)
            {
                _engine.Mixer.SetEmitterIntensity(e.Id, value);
            }
        }
    }

    /// <inheritdoc />
    public void Call(uint id)
    {
        // The engine times each animal's calls itself.
    }

    /// <inheritdoc />
    public void SetHeld(uint id, bool held)
    {
        if (_emitters.TryGetValue(id, out Emitter e) && e.Held != held)
        {
            e.Held = held;
            _engine.Mixer.SetEmitterVoice(e.Id, VoiceOf(e.Voice, held));
        }
    }

    /// <inheritdoc />
    public void Wings(Vector3 position, float phase, float beatsPerSecond, float presence)
    {
        Emitter e = _emitters.Values.FirstOrDefault(x => x.Voice.IsWings);
        if (e == null)
        {
            return;
        }
        if (Glam.DistanceSquared(e.Position, position) > 1e-4f)
        {
            _engine.Mixer.SetEmitterPosition(e.Id, position);
            e.Position = position;
        }
        _engine.Mixer.SetWingPhase(e.Id, phase, MathF.Max(beatsPerSecond, 0.05f));
        if (MathF.Abs(e.Presence - presence) > 0.05f)
        {
            _engine.Mixer.SetEmitterIntensity(e.Id, presence);
            e.Presence = presence;
        }
    }

    /// <inheritdoc />
    public void PlayCue(Cue cue, Vector3? position)
    {
        SoundPlacement at = position is Vector3 p ? SoundPlacement.At(p) : SoundPlacement.Centre;
        if (cue.Kind == CueKind.HandOver)
        {
            // Nothing may mask the hand-over and the points: the ambience and the animals keep
            // quiet for a few seconds.
            _duck = _engine.Bank.Rules.DuckSeconds;
            _engine.Mixer.SetVolume(Bus.Ambience, _engine.Bank.Rules.DuckAmbience);
            foreach (Emitter e in _emitters.Values.Where(e => !e.Voice.IsWings))
            {
                _engine.Mixer.SetEmitterIntensity(e.Id, 0f);
            }
        }
        if (ForestSoundEngine.SoundOf(cue.Kind) is OneShotSound sound)
        {
            // Only the pick-up and the hand-over play where the game says; the rest in the head.
            SoundPlacement placement = cue.Kind is CueKind.PickUp or CueKind.HandOver ? at : SoundPlacement.Centre;
            _engine.Play(sound, placement, cue.Points);
        }
    }

    /// <inheritdoc />
    public void Footsteps(float speed)
    {
        speed = _paused ? 0f : speed;
        if (MathF.Abs(speed - _footsteps) > 0.05f)
        {
            _engine.Mixer.SetLocomotionSpeed(speed);
            _footsteps = speed;
        }
    }

    /// <inheritdoc />
    public void SetAmbience(Ambience ambience) => _engine.Mixer.SetAmbience(ambience.IsTemple ? AmbienceKind.Temple : AmbienceKind.Forest);

    /// <inheritdoc />
    public void SetPaused(bool paused)
    {
        // While the menu is open the animals and the Avian (the effects bus) drop to 15 % and the
        // footsteps stop; the ambience stays.
        _paused = paused;
        _engine.Mixer.SetVolume(Bus.Effects, paused ? 0.15f : 1f);
        if (paused)
        {
            _engine.Mixer.SetLocomotionSpeed(0f);
            _footsteps = 0f;
        }
    }

    /// <inheritdoc />
    public void SetVolume(float gain)
    {
        Volume = gain;
        _engine.Mixer.SetVolume(Bus.Master, gain);
    }

    /// <inheritdoc />
    public void Update(float dt)
    {
        if (_duck > 0f)
        {
            _duck -= dt;
            if (_duck <= 0f)
            {
                _engine.Mixer.SetVolume(Bus.Ambience, 1f);
                foreach (Emitter e in _emitters.Values.Where(e => !e.Voice.IsWings))
                {
                    _engine.Mixer.SetEmitterIntensity(e.Id, e.Presence);
                }
            }
        }
    }

    /// <inheritdoc />
    public string StatusLine => string.Create(CultureInfo.InvariantCulture,
        $"sound: {_engine.Mixer.ActiveEmitters} emitters, {_engine.Mixer.ActiveOneShots} one-shots, peak {_engine.Mixer.LastPeak:0.00}");
}
