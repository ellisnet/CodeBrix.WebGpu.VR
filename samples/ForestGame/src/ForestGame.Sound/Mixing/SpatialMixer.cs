using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Sound.Dsp;

namespace ForestGame.Sound.Mixing;

/// <summary>
/// The mixing stage that turns mono sources and the listener's pose into the stereo stream (the
/// Rust engine's mixer, operation for operation): positional emitters and one-shots through the
/// <see cref="Spatializer"/>, head-locked one-shots and footsteps with equal-power panning, the
/// ambience, the reverberation, the effects, ambience and master buses, a limiter at -1 dBFS
/// (1 ms attack, 150 ms release) and a clip at +-0.99. Commands from any thread are queued and
/// applied at the start of each <see cref="Render"/> call; rendering runs in blocks of 32 samples.
/// It never needs an audio device: <see cref="Render"/> is the offline renderer as well as what a
/// device callback calls.
/// </summary>
public sealed class SpatialMixer
{
    /// <summary>Most emitters alive at once (a creation beyond that is ignored).</summary>
    public const int MaxEmitters = 48;
    /// <summary>Most Avian emitters alive at once.</summary>
    public const int MaxAvians = 8;
    /// <summary>Most one-shots sounding at once (the one started longest ago is replaced beyond that).</summary>
    public const int MaxOneShots = 24;
    /// <summary>Output limiter threshold (-1 dBFS).</summary>
    public const float Limit = 0.891f;

    private const int SubBlock = Spatializer.SubBlock;

    private sealed class Emitter
    {
        public uint Id;
        public bool Alive;
        public EmitterVoice Voice;
        public Variation Variation;
        public EmitterSource Source;
        public readonly Spatializer Spatial = new Spatializer();
        public Vector3 Position;
        public float Gain;
        public float GainTarget;
        public float GainStep;
        public bool Removing;
        public EmitterVoice? Pending;
    }

    private sealed class Shot
    {
        public bool Active;
        public ulong Started;
        public ShotSource Source;
        public SoundPlacement Placement;
        public readonly Spatializer Spatial = new Spatializer();
    }

    private abstract record Command;
    private sealed record ListenerCommand(Pose Pose) : Command;
    private sealed record CreateCommand(uint Id, EmitterVoice Voice, Vector3 Position, Variation Variation) : Command;
    private sealed record MoveCommand(uint Id, Vector3 Position) : Command;
    private sealed record VoiceCommand(uint Id, EmitterVoice Voice) : Command;
    private sealed record IntensityCommand(uint Id, float Value) : Command;
    private sealed record WingCommand(uint Id, float Phase, float BeatsPerSecond) : Command;
    private sealed record RemoveCommand(uint Id) : Command;
    private sealed record PlayCommand(ShotSource Source, SoundPlacement Placement) : Command;
    private sealed record AmbienceCommand(AmbienceKind Ambience) : Command;
    private sealed record LocomotionCommand(float Speed) : Command;
    private sealed record VolumeCommand(Bus Bus, float Gain) : Command;
    private sealed record RearCueCommand(RearCue Rear) : Command;

    private readonly ConcurrentQueue<Command> _commands = new ConcurrentQueue<Command>();
    private readonly Func<EmitterVoice, Variation, EmitterSource> _sources;
    private readonly Func<ShotSource> _footstep;
    private readonly Emitter[] _emitters = new Emitter[MaxEmitters];
    private readonly Shot[] _shots = new Shot[MaxOneShots];
    private readonly List<ShotSource> _steps = new List<ShotSource>();
    private Pose _pose = Pose.Identity;
    private readonly Soundscape _soundscape;
    private readonly Reverb _reverb;
    private Smoothed _send = Smoothed.Create(0f, 1f);
    private Smoothed _master = Smoothed.Create(1f, 0.03f);
    private Smoothed _ambGain = Smoothed.Create(1f, 0.03f);
    private Smoothed _fxGain = Smoothed.Create(1f, 0.03f);
    private float _stepRate;
    private float _stepPhase = 0.9f;
    private float _stepPan = 0.12f;
    private float _limiter = 1f;
    private ulong _clock;
    private RearCue _rear;
    private uint _nextId = 1;
    private readonly float[] _fxL = new float[SubBlock], _fxR = new float[SubBlock], _fxSend = new float[SubBlock];
    private readonly float[] _ambL = new float[SubBlock], _ambR = new float[SubBlock], _ambSend = new float[SubBlock];
    private readonly float[] _mono = new float[SubBlock];
    private readonly float[] _revIn = new float[SubBlock], _revL = new float[SubBlock], _revR = new float[SubBlock];

    /// <summary>A mixer.</summary>
    /// <param name="sources">Makes an emitter's source for a voice and an individual's variation.</param>
    /// <param name="footstep">Makes the next footstep's sound (null: no footsteps).</param>
    /// <param name="soundscape">The ambience (null: none).</param>
    /// <param name="rear">The rear cue.</param>
    public SpatialMixer(Func<EmitterVoice, Variation, EmitterSource> sources, Func<ShotSource> footstep, Soundscape soundscape, RearCue rear)
    {
        _sources = sources;
        _footstep = footstep;
        _soundscape = soundscape ?? new Soundscape(null, null);
        _reverb = new Reverb(ReverbSettingsFor(AmbienceKind.Silent));
        _rear = rear;
        for (int i = 0; i < MaxEmitters; i++)
        {
            _emitters[i] = new Emitter();
        }
        for (int i = 0; i < MaxOneShots; i++)
        {
            _shots[i] = new Shot();
        }
    }

    /// <summary>The reverberation of each ambience (silent: rt60 0.6 s, 4 kHz, wet 0; forest 1.1 s, 3.5 kHz, 0.6; temple 4.5 s, 6 kHz, 0.9).</summary>
    /// <param name="a">The ambience.</param>
    /// <returns>Its settings.</returns>
    public static ReverbSettings ReverbSettingsFor(AmbienceKind a) => a switch
    {
        AmbienceKind.Forest => new ReverbSettings(1.1f, 3_500f, 0.6f),
        AmbienceKind.Temple => new ReverbSettings(4.5f, 6_000f, 0.9f),
        _ => new ReverbSettings(0.6f, 4_000f, 0f),
    };

    /// <summary>The level at which the effects are sent to the reverberation in each ambience.</summary>
    /// <param name="a">The ambience.</param>
    /// <returns>0 silent, 0.15 forest, 0.35 temple.</returns>
    public static float SendLevel(AmbienceKind a) => a switch
    {
        AmbienceKind.Forest => 0.15f,
        AmbienceKind.Temple => 0.35f,
        _ => 0f,
    };

    /// <summary>Emitters alive after the last render.</summary>
    public int ActiveEmitters { get; private set; }

    /// <summary>One-shots sounding after the last render.</summary>
    public int ActiveOneShots { get; private set; }

    /// <summary>Highest absolute output sample of the last render.</summary>
    public float LastPeak { get; private set; }

    /// <summary>Lowest limiter gain of the last render (1: the limiter did not act).</summary>
    public float LastLimiterGain { get; private set; } = 1f;

    /// <summary>Frames rendered so far.</summary>
    public ulong FramesRendered => _clock;

    /// <summary>Sets the listener's head pose (taken at the start of the next render).</summary>
    /// <param name="head">Centre of the head and its orientation, world.</param>
    public void SetListenerPose(in Pose head) => _commands.Enqueue(new ListenerCommand(head));

    /// <summary>The listener's pose as the renderer last applied it (read on the rendering thread, or after a render).</summary>
    public Pose ListenerPose => _pose;

    /// <summary>Creates a positional emitter that sounds until removed.</summary>
    /// <param name="voice">Its voice.</param>
    /// <param name="position">Where, world.</param>
    /// <param name="variation">The individual's variation.</param>
    /// <returns>The emitter's id.</returns>
    public uint CreateEmitter(EmitterVoice voice, Vector3 position, Variation variation)
    {
        uint id = _nextId++;
        _commands.Enqueue(new CreateCommand(id, voice, position, variation));
        return id;
    }

    /// <summary>Moves an emitter.</summary>
    /// <param name="id">The emitter.</param>
    /// <param name="position">Where, world.</param>
    public void SetEmitterPosition(uint id, Vector3 position) => _commands.Enqueue(new MoveCommand(id, position));

    /// <summary>Changes an emitter's voice (calling and held of one animal: no fade; another kind: a 30 ms cross-fade).</summary>
    /// <param name="id">The emitter.</param>
    /// <param name="voice">The new voice.</param>
    public void SetEmitterVoice(uint id, EmitterVoice voice) => _commands.Enqueue(new VoiceCommand(id, voice));

    /// <summary>Sets an emitter's intensity, 0 to 1.</summary>
    /// <param name="id">The emitter.</param>
    /// <param name="value">0 to 1.</param>
    public void SetEmitterIntensity(uint id, float value) => _commands.Enqueue(new IntensityCommand(id, Math.Clamp(value, 0f, 1f)));

    /// <summary>Gives the Avian's wing-beat phase (cycles, 0 at the top of the stroke) and beat rate.</summary>
    /// <param name="id">The Avian's emitter.</param>
    /// <param name="phase">0 to 1.</param>
    /// <param name="beatsPerSecond">Beats per second.</param>
    public void SetWingPhase(uint id, float phase, float beatsPerSecond)
        => _commands.Enqueue(new WingCommand(id, Glam.RemEuclid(phase, 1f), Math.Clamp(beatsPerSecond, 0f, 20f)));

    /// <summary>Removes an emitter (it fades out over 60 ms).</summary>
    /// <param name="id">The emitter.</param>
    public void RemoveEmitter(uint id) => _commands.Enqueue(new RemoveCommand(id));

    /// <summary>Plays a one-shot sound.</summary>
    /// <param name="source">Its sound.</param>
    /// <param name="placement">In the head or at a place.</param>
    public void Play(ShotSource source, SoundPlacement placement) => _commands.Enqueue(new PlayCommand(source, placement));

    /// <summary>Changes the background soundscape and the reverberation with it.</summary>
    /// <param name="ambience">The ambience.</param>
    public void SetAmbience(AmbienceKind ambience) => _commands.Enqueue(new AmbienceCommand(ambience));

    /// <summary>The player's walking speed, metres per second: footsteps sound from 0.2 m/s.</summary>
    /// <param name="metresPerSecond">The speed.</param>
    public void SetLocomotionSpeed(float metresPerSecond) => _commands.Enqueue(new LocomotionCommand(MathF.Max(metresPerSecond, 0f)));

    /// <summary>Sets a bus's gain (0 to 2; smoothed over 30 ms).</summary>
    /// <param name="bus">The bus.</param>
    /// <param name="gain">Linear gain.</param>
    public void SetVolume(Bus bus, float gain) => _commands.Enqueue(new VolumeCommand(bus, Math.Clamp(gain, 0f, 2f)));

    /// <summary>Changes the rear cue.</summary>
    /// <param name="rear">The cue.</param>
    public void SetRearCue(RearCue rear)
        => _commands.Enqueue(new RearCueCommand(new RearCue(Math.Clamp(rear.HighCutDb, 0f, 30f), Math.Clamp(rear.LevelDb, 0f, 12f))));

    private int Find(uint id)
    {
        for (int i = 0; i < MaxEmitters; i++)
        {
            if (_emitters[i].Alive && _emitters[i].Id == id)
            {
                return i;
            }
        }
        return -1;
    }

    private int AliveAvians()
    {
        int n = 0;
        foreach (Emitter e in _emitters)
        {
            if (e.Alive && e.Voice.Kind == VoiceKind.Avian)
            {
                n++;
            }
        }
        return n;
    }

    private void Apply(Command command)
    {
        switch (command)
        {
            case ListenerCommand c:
                _pose = c.Pose;
                break;
            case CreateCommand c:
            {
                int slot = Array.FindIndex(_emitters, e => !e.Alive);
                if (slot < 0 || (c.Voice.Kind == VoiceKind.Avian && AliveAvians() >= MaxAvians))
                {
                    return;
                }
                Emitter e = _emitters[slot];
                e.Id = c.Id;
                e.Alive = true;
                e.Voice = c.Voice;
                e.Variation = c.Variation;
                e.Source = _sources(c.Voice, c.Variation);
                e.Spatial.Reset();
                e.Position = c.Position;
                e.Gain = 0f;
                e.GainTarget = 1f;
                e.GainStep = 1f / (0.02f * DspMath.SR);
                e.Removing = false;
                e.Pending = null;
                break;
            }
            case MoveCommand c:
            {
                int i = Find(c.Id);
                if (i >= 0)
                {
                    _emitters[i].Position = c.Position;
                }
                break;
            }
            case VoiceCommand c:
            {
                int i = Find(c.Id);
                if (i < 0)
                {
                    break;
                }
                Emitter e = _emitters[i];
                if (e.Voice.IsAnimal && c.Voice.IsAnimal && e.Voice.Species == c.Voice.Species)
                {
                    e.Source?.SetHeld(c.Voice.Kind == VoiceKind.AnimalHeld);
                    e.Voice = c.Voice;
                }
                else if (e.Voice != c.Voice)
                {
                    e.Pending = c.Voice;
                    e.GainTarget = 0f;
                    e.GainStep = 1f / (0.03f * DspMath.SR);
                }
                break;
            }
            case IntensityCommand c:
            {
                int i = Find(c.Id);
                if (i >= 0)
                {
                    _emitters[i].Source?.SetIntensity(c.Value);
                }
                break;
            }
            case WingCommand c:
            {
                int i = Find(c.Id);
                if (i >= 0)
                {
                    _emitters[i].Source?.SetWing(c.Phase, c.BeatsPerSecond);
                }
                break;
            }
            case RemoveCommand c:
            {
                int i = Find(c.Id);
                if (i >= 0)
                {
                    Emitter e = _emitters[i];
                    e.Removing = true;
                    e.GainTarget = 0f;
                    e.GainStep = 1f / (0.06f * DspMath.SR);
                }
                break;
            }
            case PlayCommand c:
            {
                int slot = Array.FindIndex(_shots, s => !s.Active);
                if (slot < 0)
                {
                    // Replace the oldest.
                    slot = 0;
                    for (int i = 0; i < MaxOneShots; i++)
                    {
                        if (_shots[i].Started < _shots[slot].Started)
                        {
                            slot = i;
                        }
                    }
                }
                Shot s = _shots[slot];
                s.Active = true;
                s.Started = _clock;
                s.Placement = c.Placement;
                s.Spatial.Reset();
                s.Source = c.Source;
                break;
            }
            case AmbienceCommand c:
                _soundscape.Set(c.Ambience);
                _reverb.Set(ReverbSettingsFor(c.Ambience));
                _send.Target = SendLevel(c.Ambience);
                break;
            case LocomotionCommand c:
                _stepRate = c.Speed < 0.2f ? 0f : MathF.Min(0.6f + 0.85f * c.Speed, 2.6f);
                break;
            case VolumeCommand c:
                switch (c.Bus)
                {
                    case Bus.Master:
                        _master.Target = c.Gain;
                        break;
                    case Bus.Ambience:
                        _ambGain.Target = c.Gain;
                        break;
                    default:
                        _fxGain.Target = c.Gain;
                        break;
                }
                break;
            case RearCueCommand c:
                _rear = c.Rear;
                break;
        }
    }

    /// <summary>
    /// Applies the commands given so far, then renders <c>output.Length / 2</c> frames of
    /// interleaved stereo (left, right, ...), overwriting <paramref name="output"/>.
    /// </summary>
    /// <param name="output">Interleaved stereo, 48 kHz.</param>
    public void Render(Span<float> output)
    {
        while (_commands.TryDequeue(out Command c))
        {
            Apply(c);
        }
        int frames = output.Length / 2;
        int done = 0;
        float peak = 0f;
        float minGain = 1f;
        while (done < frames)
        {
            int n = Math.Min(frames - done, SubBlock);
            (float p, float g) = RenderBlock(output.Slice(done * 2, n * 2), n);
            peak = MathF.Max(peak, p);
            minGain = MathF.Min(minGain, g);
            done += n;
        }
        LastPeak = peak;
        LastLimiterGain = minGain;
        int emitters = 0;
        foreach (Emitter e in _emitters)
        {
            emitters += e.Alive ? 1 : 0;
        }
        int shots = 0;
        foreach (Shot s in _shots)
        {
            shots += s.Active ? 1 : 0;
        }
        ActiveEmitters = emitters;
        ActiveOneShots = shots;
    }

    private (float Peak, float MinGain) RenderBlock(Span<float> output, int n)
    {
        Span<float> fxL = _fxL.AsSpan(0, n), fxR = _fxR.AsSpan(0, n), fxSend = _fxSend.AsSpan(0, n);
        Span<float> ambL = _ambL.AsSpan(0, n), ambR = _ambR.AsSpan(0, n), ambSend = _ambSend.AsSpan(0, n);
        Span<float> mono = _mono.AsSpan(0, n);
        fxL.Clear();
        fxR.Clear();
        fxSend.Clear();
        ambL.Clear();
        ambR.Clear();
        ambSend.Clear();

        Quaternion inv = Glam.Inverse(Glam.Normalize(_pose.Orientation));
        Vector3 head = _pose.Position;

        // Emitters.
        foreach (Emitter e in _emitters)
        {
            if (!e.Alive)
            {
                continue;
            }
            if (e.Source != null)
            {
                e.Source.Render(mono);
            }
            else
            {
                mono.Clear();
            }
            for (int i = 0; i < n; i++)
            {
                if (e.Gain < e.GainTarget)
                {
                    e.Gain = MathF.Min(e.Gain + e.GainStep, e.GainTarget);
                }
                else if (e.Gain > e.GainTarget)
                {
                    e.Gain = MathF.Max(e.Gain - e.GainStep, e.GainTarget);
                }
                mono[i] *= e.Gain;
            }
            Vector3 rel = Glam.Rotate(inv, e.Position - head);
            e.Spatial.Process(mono, rel, _rear, fxL, fxR, fxSend);
            if (e.Gain == 0f && e.GainTarget == 0f)
            {
                if (e.Removing)
                {
                    e.Alive = false;
                    e.Source = null;
                }
                else if (e.Pending is EmitterVoice v)
                {
                    e.Pending = null;
                    e.Source = _sources(v, e.Variation);
                    e.Voice = v;
                    e.GainTarget = 1f;
                    e.GainStep = 1f / (0.03f * DspMath.SR);
                }
            }
        }

        // One-shots.
        foreach (Shot s in _shots)
        {
            if (!s.Active)
            {
                continue;
            }
            mono.Clear();
            s.Source.RenderAdd(mono);
            if (s.Placement.IsHeadLocked)
            {
                float a = (Math.Clamp(s.Placement.Pan, -1f, 1f) + 1f) * (MathF.PI / 4f);
                float gr = MathF.Sin(a), gl = MathF.Cos(a);
                for (int i = 0; i < n; i++)
                {
                    fxL[i] += mono[i] * gl;
                    fxR[i] += mono[i] * gr;
                    fxSend[i] += mono[i] * 0.7f;
                }
            }
            else
            {
                Vector3 rel = Glam.Rotate(inv, s.Placement.Position - head);
                s.Spatial.Process(mono, rel, _rear, fxL, fxR, fxSend);
            }
            if (!s.Source.Busy)
            {
                s.Active = false;
                s.Source = null;
            }
        }

        // Footsteps.
        if (_stepRate > 0f)
        {
            _stepPhase += _stepRate * n / DspMath.SR;
            if (_stepPhase >= 1f)
            {
                _stepPhase -= 1f;
                _stepPan = -_stepPan;
                ShotSource step = _footstep?.Invoke();
                if (step != null)
                {
                    _steps.Add(step);
                }
            }
        }
        else
        {
            _stepPhase = 0.9f;
        }
        if (_steps.Count > 0)
        {
            mono.Clear();
            foreach (ShotSource step in _steps)
            {
                step.RenderAdd(mono);
            }
            _steps.RemoveAll(s => !s.Busy);
            float a = (_stepPan + 1f) * (MathF.PI / 4f);
            float gr = MathF.Sin(a), gl = MathF.Cos(a);
            for (int i = 0; i < n; i++)
            {
                fxL[i] += mono[i] * gl;
                fxR[i] += mono[i] * gr;
            }
        }

        // Ambience.
        _soundscape.Render(1f, ambL, ambR, ambSend);

        // Reverberation input and output.
        Span<float> revIn = _revIn.AsSpan(0, n), revL = _revL.AsSpan(0, n), revR = _revR.AsSpan(0, n);
        revL.Clear();
        revR.Clear();
        float fxG = _fxGain.Advance(n);
        float ambG = _ambGain.Advance(n);
        float send = _send.Advance(n);
        for (int i = 0; i < n; i++)
        {
            revIn[i] = fxSend[i] * send * fxG + ambSend[i] * ambG;
        }
        _reverb.Process(revIn, revL, revR);

        // Sum, limit, write.
        float peak = 0f;
        float minGain = 1f;
        float release = 1f - MathF.Exp(-1f / (0.15f * DspMath.SR));
        float attack = 1f - MathF.Exp(-1f / (0.001f * DspMath.SR));
        for (int i = 0; i < n; i++)
        {
            float m = _master.Next();
            float l = (fxL[i] * fxG + ambL[i] * ambG + revL[i]) * m;
            float r = (fxR[i] * fxG + ambR[i] * ambG + revR[i]) * m;
            float level = MathF.Max(MathF.Abs(l), MathF.Abs(r));
            float want = level * _limiter > Limit ? Limit / level : 1f;
            float k = want < _limiter ? attack : release;
            _limiter += (want - _limiter) * k;
            l *= _limiter;
            r *= _limiter;
            minGain = MathF.Min(minGain, _limiter);
            l = Math.Clamp(l, -0.99f, 0.99f);
            r = Math.Clamp(r, -0.99f, 0.99f);
            peak = MathF.Max(MathF.Max(peak, MathF.Abs(l)), MathF.Abs(r));
            output[2 * i] = l;
            output[2 * i + 1] = r;
        }
        _clock += (ulong)n;
        return (peak, minGain);
    }
}
