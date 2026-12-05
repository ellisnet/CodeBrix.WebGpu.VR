using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Sim;

namespace ForestGame.Rules.Present;

/// <summary>
/// Keeps <see cref="IVisuals"/> and <see cref="ISounds"/> in step with the simulation: loads the
/// level when the game enters it, spawns, moves, animates, highlights and removes the animals and
/// the Avian, fades during the transport, and turns the game's events into sounds.
/// </summary>
public sealed class Presenter
{
    /// <summary>The Avian's thing id.</summary>
    public const uint AvianId = 1;
    /// <summary>The animals' thing ids: this plus the animal's id.</summary>
    public const uint AnimalsId = 1000;
    /// <summary>How many animals sound at once (the nearest ones): one or two heard clearly, never a chorus.</summary>
    public const int AudibleAnimals = 2;
    /// <summary>How often the sounding animals are chosen again, seconds.</summary>
    public const float ChooseEvery = 1.5f;
    /// <summary>The points chime follows the hand-over sound by this long, seconds.</summary>
    public const float PointsDelay = 0.8f;

    private readonly struct Loaded : IEquatable<Loaded>
    {
        public Loaded(bool temple, ulong seed, Temple which)
        {
            IsTemple = temple;
            Seed = seed;
            Which = which;
        }

        public bool IsTemple { get; }

        public ulong Seed { get; }

        public Temple Which { get; }

        public bool Equals(Loaded other) => other.IsTemple == IsTemple && (IsTemple ? other.Which == Which : other.Seed == Seed);

        public override bool Equals(object obj) => obj is Loaded l && Equals(l);

        public override int GetHashCode() => HashCode.Combine(IsTemple, Seed, Which);
    }

    private readonly List<(float Left, Cue Cue)> _pending = new List<(float, Cue)>();
    private List<uint> _audible = new List<uint>();
    private float _chooseIn;
    private Loaded? _loaded;
    private readonly Dictionary<uint, (Animation Animation, Highlight Highlight)> _animals = new Dictionary<uint, (Animation, Highlight)>();
    private bool _avian;
    private bool _paused;

    /// <summary>The animals that sound now.</summary>
    public IReadOnlyList<uint> Audible => _audible;

    private static Animation AnimationOf(Activity activity, float gait) => activity.Kind switch
    {
        ActivityKind.Idle or ActivityKind.Gone => Animation.Idle,
        ActivityKind.Turn => Animation.Turn,
        ActivityKind.Walk => Animation.Walk(gait),
        ActivityKind.Hop => Animation.Hop(MathF.Min(activity.Value / Animal.HopTime, 1f)),
        _ => Animation.Held,
    };

    /// <summary>
    /// Chooses which animals sound: the nearest few to the listener (kept a while, so the choice
    /// does not flicker), plus the one held or carried by the Avian.
    /// </summary>
    private void SyncVoices(Game game, ISounds sounds, Vector3 listener, float dt)
    {
        _chooseIn -= dt;
        bool Present(uint id) => game.GetAnimal(id) is Animal a && a.Present;
        if (_chooseIn <= 0f || _audible.Any(id => !Present(id)))
        {
            _chooseIn = ChooseEvery;
            List<(float Distance, uint Id)> free = game.Animals
                .Where(a => a.Present && a.Activity.Kind != ActivityKind.Held)
                .Select(a => (Glam.Distance(a.Position, listener), a.Id))
                .OrderBy(f => f.Item1)
                .ToList();
            List<uint> chosen = free.Take(AudibleAnimals).Select(f => f.Id).ToList();
            if (game.Held is Held h)
            {
                chosen.Add(h.Id);
            }
            if (game.Avian.Carrying is uint c && game.Avian.Visible)
            {
                chosen.Add(c);
            }
            foreach (uint id in _audible.Where(id => !chosen.Contains(id)))
            {
                sounds.RemoveEmitter(AnimalsId + id);
            }
            for (int rank = 0; rank < chosen.Count; rank++)
            {
                uint id = chosen[rank];
                if (!_audible.Contains(id) && game.GetAnimal(id) is Animal a)
                {
                    sounds.SetEmitter(AnimalsId + id, Voice.Animal(a.Species), a.BodyCenter);
                    if (a.Activity.Kind == ActivityKind.Held || game.Avian.Carrying == id)
                    {
                        sounds.SetHeld(AnimalsId + id, true);
                    }
                }
                sounds.SetIntensity(AnimalsId + id, rank == 0 ? 0.5f : 0.3f);
            }
            _audible = chosen;
        }
        foreach (uint id in _audible)
        {
            if (game.GetAnimal(id) is Animal a)
            {
                Vector3 at = game.Avian.Carrying == id ? game.Avian.Position - Vector3.UnitY * 0.3f : a.BodyCenter;
                sounds.SetEmitter(AnimalsId + id, Voice.Animal(a.Species), at);
            }
        }
    }

    private void ClearThings(IVisuals visuals, ISounds sounds)
    {
        foreach (uint id in _animals.Keys)
        {
            visuals.Remove(AnimalsId + id);
        }
        foreach (uint id in _audible)
        {
            sounds.RemoveEmitter(AnimalsId + id);
        }
        _audible.Clear();
        _chooseIn = 0f;
        _animals.Clear();
        if (_avian)
        {
            visuals.Remove(AvianId);
            sounds.RemoveEmitter(AvianId);
            _avian = false;
        }
    }

    /// <summary>
    /// Brings the presentation up to date with <paramref name="game"/> after a step whose events
    /// were <paramref name="events"/>.
    /// </summary>
    /// <param name="game">The game.</param>
    /// <param name="events">The events of the step.</param>
    /// <param name="visuals">The visuals.</param>
    /// <param name="sounds">The sounds.</param>
    /// <param name="listener">The head's world position.</param>
    /// <param name="dt">The frame's length, seconds.</param>
    public void Sync(Game game, IReadOnlyList<GameEvent> events, IVisuals visuals, ISounds sounds, Vector3 listener, float dt)
    {
        // Cues waiting for their moment (the points chime follows the hand-over sound).
        var due = new List<Cue>();
        for (int i = 0; i < _pending.Count;)
        {
            (float left, Cue cue) = _pending[i];
            left -= dt;
            if (left <= 0f)
            {
                due.Add(cue);
                _pending.RemoveAt(i);
            }
            else
            {
                _pending[i] = (left, cue);
                i++;
            }
        }
        foreach (Cue cue in due)
        {
            sounds.PlayCue(cue, null);
        }
        // The level.
        Loaded forestLoaded = new Loaded(false, game.Forest.Seed, default);
        Loaded want = game.Phase.Kind switch
        {
            PhaseKind.Forest => forestLoaded,
            PhaseKind.Transport when game.Phase.T >= Game.TransportTime * 0.5f => new Loaded(true, 0, game.Phase.Temple),
            PhaseKind.Transport => _loaded ?? forestLoaded,
            _ => new Loaded(true, 0, game.Phase.Temple),
        };
        if (!(_loaded is Loaded l && l.Equals(want)))
        {
            ClearThings(visuals, sounds);
            if (!want.IsTemple)
            {
                visuals.LoadLevel(Level.OfForest(game.Forest));
                visuals.Preload(Level.OfTemple(game.DestinedTemple));
                sounds.SetAmbience(Ambience.Forest);
            }
            else
            {
                visuals.LoadLevel(Level.OfTemple(want.Which));
                sounds.SetAmbience(Ambience.OfTemple(want.Which));
            }
            _loaded = want;
        }
        // Fade during the transport: to a warm white and back, fully white for the middle 1.5 s
        // (the scene is not drawn then: the level changes behind it at no GPU cost).
        Level level = want.IsTemple ? Level.OfTemple(want.Which) : Level.OfForest(game.Forest);
        SceneEnvironment environment = SceneEnvironment.For(level);
        if (game.Phase.Kind == PhaseKind.Transport)
        {
            float f = 1f - MathF.Abs(game.Phase.T / Game.TransportTime * 2f - 1f);
            environment.Overlay = new Vector4(1f, 0.96f, 0.88f, MathF.Min(f * 1.6f, 1f));
        }
        visuals.SetEnvironment(environment);
        // The animals (in the forest only).
        if (!want.IsTemple)
        {
            foreach (Animal a in game.Animals)
            {
                bool carried = game.Avian.Carrying == a.Id && game.Avian.Visible;
                if (!a.Present && !carried)
                {
                    if (_animals.Remove(a.Id))
                    {
                        visuals.Remove(AnimalsId + a.Id);
                    }
                    continue;
                }
                uint id = AnimalsId + a.Id;
                Vector3 position;
                float heading;
                Animation animation;
                if (carried)
                {
                    Quaternion q = Glam.FromRotationY(game.Avian.Heading);
                    position = game.Avian.Position + Glam.Rotate(q, new Vector3(0f, -0.45f, -0.3f)) - Vector3.UnitY * a.Species.Height() * 0.6f;
                    heading = game.Avian.Heading + 1.57f;
                    animation = Animation.Held;
                }
                else if (a.Activity.Kind == ActivityKind.Held)
                {
                    position = a.Position - Vector3.UnitY * (a.Species.Height() * 0.6f);
                    heading = a.Heading;
                    animation = Animation.Held;
                }
                else
                {
                    position = a.Position;
                    heading = a.Heading;
                    animation = AnimationOf(a.Activity, a.Gait);
                }
                var placement = new Placement(position, heading);
                Highlight highlight = game.Candidate switch
                {
                    (uint c, Reach.Ready) when c == a.Id => Highlight.Ready,
                    (uint c, Reach.Near) when c == a.Id => Highlight.InReach,
                    _ => Highlight.None,
                };
                if (!_animals.TryGetValue(a.Id, out (Animation Animation, Highlight Highlight) state))
                {
                    visuals.Spawn(id, ThingKind.Animal(a.Species), a.Variant, placement);
                    visuals.SetAnimation(id, animation);
                    visuals.SetHighlight(id, highlight);
                    _animals[a.Id] = (animation, highlight);
                }
                else
                {
                    visuals.SetPlacement(id, placement);
                    if (state.Animation != animation)
                    {
                        if ((state.Animation == Animation.Held) != (animation == Animation.Held))
                        {
                            sounds.SetHeld(id, animation == Animation.Held);
                        }
                        visuals.SetAnimation(id, animation);
                        state.Animation = animation;
                    }
                    if (state.Highlight != highlight)
                    {
                        visuals.SetHighlight(id, highlight);
                        state.Highlight = highlight;
                    }
                    _animals[a.Id] = state;
                }
            }
            SyncVoices(game, sounds, listener, dt);
            // The Avian.
            Avian av = game.Avian;
            var avianPlacement = new Placement(av.Position, av.Heading);
            if (!_avian)
            {
                visuals.Spawn(AvianId, ThingKind.Avian, 0, avianPlacement);
                _avian = true;
            }
            visuals.SetPlacement(AvianId, avianPlacement);
            visuals.SetAnimation(AvianId, Animation.Fly(av.WingPhase, av.FlapAmplitude));
            visuals.SetVisible(AvianId, av.Visible);
            if (av.Visible)
            {
                sounds.SetEmitter(AvianId, Voice.Wings, av.Position);
                float presence = av.Ready ? 1f : 0.3f;
                sounds.Wings(av.Position, av.WingPhase, av.BeatRate, presence);
            }
        }
        // Sounds of the events.
        foreach (GameEvent e in events)
        {
            switch (e)
            {
                case GameEvent.Call call:
                    sounds.Call(AnimalsId + call.Id);
                    break;
                case GameEvent.InReach inReach:
                    sounds.PlayCue(CueKind.InReach, game.GetAnimal(inReach.Id)?.BodyCenter);
                    break;
                case GameEvent.PickedUp:
                    sounds.PlayCue(CueKind.PickUp, null);
                    break;
                case GameEvent.SetDown setDown:
                    sounds.PlayCue(CueKind.SetDown, game.GetAnimal(setDown.Id)?.Position);
                    break;
                case GameEvent.AvianArrived:
                    sounds.PlayCue(CueKind.AvianArrives, game.Avian.Position);
                    break;
                case GameEvent.HandedOver handed:
                    sounds.PlayCue(CueKind.HandOver, game.Avian.Position);
                    _pending.Add((PointsDelay, new Cue(CueKind.Points, handed.Points)));
                    break;
                case GameEvent.Won:
                    sounds.PlayCue(CueKind.Win, null);
                    break;
                case GameEvent.TransportStarted:
                    sounds.PlayCue(CueKind.Transport, null);
                    break;
                case GameEvent.MenuOpened:
                    sounds.PlayCue(CueKind.MenuOpen, null);
                    break;
                case GameEvent.MenuMoved:
                    sounds.PlayCue(CueKind.MenuMove, null);
                    break;
                case GameEvent.MenuClosed:
                    sounds.PlayCue(CueKind.MenuClose, null);
                    break;
                case GameEvent.Restarted:
                    sounds.PlayCue(CueKind.Restart, null);
                    break;
            }
        }
        if (game.Paused != _paused)
        {
            _paused = game.Paused;
            sounds.SetPaused(_paused);
        }
    }
}
