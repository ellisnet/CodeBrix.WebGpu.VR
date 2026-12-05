using System;
using System.Collections.Generic;
using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Sim;

/// <summary>
/// The game: phases (forest, transport, temple), the held animal, scoring, the Avian's errand,
/// the player's flight (<see cref="Flight"/>: the altitude, changed with the grip buttons, and which
/// obstacles still block at it, <see cref="Blocking"/>), and what the in-game menu means for it. Pure simulation: no rendering, sound or devices; the
/// application feeds a <see cref="FrameIn"/> each frame and reads the state and the
/// <see cref="GameEvent"/>s.
/// </summary>
/// <remarks>
/// The menu itself (the hold ring, the highlight, pointing, the trigger's arming) is the VR
/// library's; the application passes its events on: <see cref="OpenMenu"/> pauses the world until
/// <see cref="CloseMenu"/>, <see cref="MoveMenu"/> follows the highlight (for its sound) and
/// <see cref="ChooseMenuItem"/> acts on the chosen entry (RESTART and QUIT are the game's).
/// </remarks>
public sealed class Game
{
    /// <summary>Points needed to win.</summary>
    public const uint WinScore = 100;
    /// <summary>Seconds between the winning hand-over and the start of the transport.</summary>
    public const float WinPause = 2.5f;
    /// <summary>Both hands must be tracked this long before a held animal goes between them, seconds.</summary>
    public const float HandsTrackedAfter = 0.2f;
    /// <summary>After this long without tracking a held animal goes back in front of the chest, seconds.</summary>
    public const float HandsLostAfter = 0.4f;
    /// <summary>Time constant with which a held animal follows its place, seconds.</summary>
    public const float HeldSmoothing = 0.08f;
    /// <summary>How long the transport to the temple takes, seconds.</summary>
    public const float TransportTime = 4f;

    private List<GameEvent> _events;
    private Rng _rng;
    private bool _latchLeft;
    private bool _latchRight;
    private bool _onHold;
    private float _trackedFor;
    private float _untrackedFor;
    private bool _handsSteady;
    private Vector3? _heldPoint;

    /// <summary>A new game.</summary>
    /// <param name="options">How to start it.</param>
    public Game(GameOptions options)
    {
        Init(options);
    }

    /// <summary>How it was started.</summary>
    public GameOptions Options { get; private set; }

    /// <summary>The forest.</summary>
    public Forest Forest { get; private set; }

    /// <summary>The animals (index = id).</summary>
    public List<Animal> Animals { get; private set; }

    /// <summary>The Avian.</summary>
    public Avian Avian { get; private set; }

    /// <summary>The phase.</summary>
    public Phase Phase { get; private set; }

    /// <summary>Points.</summary>
    public uint Score { get; set; }

    /// <summary>The animal in the player's hands.</summary>
    public Held? Held { get; private set; }

    /// <summary>The animal within reach (highlighted) and how close to picking it up.</summary>
    public (uint Id, Reach Reach)? Candidate { get; private set; }

    /// <summary>
    /// An animal the player would be within reach of if they were on the ground, while they are in the air above the
    /// ground tolerance (animals are picked up only at ground level): the presentation says to land.
    /// </summary>
    public uint? AnimalBelow { get; private set; }

    /// <summary>Both triggers held now.</summary>
    public bool BothTriggers { get; private set; }

    /// <summary>Releasing now would give the animal to the Avian.</summary>
    public bool CanGive { get; private set; }

    /// <summary>Whether the menu is open (the world is paused).</summary>
    public bool MenuOpen { get; private set; }

    /// <summary>The menu entry highlighted while it is open.</summary>
    public MenuItem MenuSelected { get; private set; }

    /// <summary>The temple the player will reach on winning (chosen at the start, so that it can be loaded in good time).</summary>
    public Temple DestinedTemple { get; private set; }

    /// <summary>The last hand-over: species, points and when (seconds of play), for the display.</summary>
    public (Species Species, uint Points, float At)? LastPoints { get; private set; }

    /// <summary>Seconds since the score reached 100 (while waiting to be transported).</summary>
    public float? WonFor { get; private set; }

    /// <summary>
    /// A DIAGNOSTIC (the application's <c>--diagnostic-win-at</c>): wins the game now, as if the last animal had been
    /// handed over - the score is raised to <see cref="WinScore"/> if it is lower, and the win follows as usual (the
    /// <see cref="GameEvent.Won"/> event, the pause, the transport to the destined temple). Only in the forest and
    /// before a win; otherwise nothing. For measuring the transport without controllers.
    /// </summary>
    public void DiagnosticWin()
    {
        if (Phase.Kind != PhaseKind.Forest || WonFor != null)
        {
            return;
        }
        Score = Math.Max(Score, WinScore);
        WonFor = 0f;
        _events.Add(new GameEvent.Won(Score));
    }

    /// <summary>Counters.</summary>
    public Stats Stats { get; private set; }

    /// <summary>The walls of a temple (from its geometry), when known.</summary>
    public (Temple Temple, Walls Walls)? TempleWalls { get; set; }

    /// <summary>
    /// The player's altitude (the height of their play space's floor above the ground) and how it changes: the
    /// application sends <see cref="Flight.Altitude"/> to the headset's play space. Its counters run over the whole
    /// session (restarts included).
    /// </summary>
    public Flight Flight { get; private set; } = new Flight();

    /// <summary>Which obstacles block walking at the player's altitude (the application's walk area follows it).</summary>
    public Blocking Blocking { get; private set; }

    private void Init(GameOptions options)
    {
        Forest forest = Forest.Generate(options.Seed);
        List<Animal> animals = Animal.Populate(forest, options.Seed);
        var rng = new Rng(options.Seed ^ 0x9a3eUL);
        var avian = new Avian(new Vector3(0f, 1.6f, 0f), rng.Fork());
        Temple destined = options.Temple ?? TempleInfo.All[rng.Below(4)];
        DestinedTemple = destined;
        Options = options;
        Forest = forest;
        Animals = animals;
        Avian = avian;
        Phase = Phase.Forest;
        Score = options.StartScore;
        Held = null;
        Candidate = null;
        AnimalBelow = null;
        BothTriggers = false;
        CanGive = false;
        MenuOpen = false;
        MenuSelected = MenuItem.Resume;
        LastPoints = null;
        WonFor = null;
        Stats = default;
        TempleWalls = null;
        Flight.Land();
        Blocking = new Blocking();
        _events = new List<GameEvent> { new GameEvent.Teleport(Vector3.Zero, 0f) };
        _rng = rng;
        _latchLeft = false;
        _latchRight = false;
        _onHold = false;
        _trackedFor = 0f;
        _untrackedFor = 0f;
        _handsSteady = false;
        _heldPoint = null;
        UpdateBlocking();
    }

    /// <summary>Takes the events since the last call.</summary>
    /// <returns>The events, oldest first.</returns>
    public List<GameEvent> TakeEvents()
    {
        List<GameEvent> e = _events;
        _events = new List<GameEvent>();
        return e;
    }

    /// <summary>Whether the world is paused (menu open).</summary>
    public bool Paused => MenuOpen;

    /// <summary>Whether the player may move with the sticks now.</summary>
    public bool MayMove => !Paused && !_onHold && Phase.Kind != PhaseKind.Transport;

    /// <summary>Whether the application holds the game (see <see cref="FrameIn.OnHold"/>).</summary>
    public bool OnHold => _onHold;

    /// <summary>The animal with <paramref name="id"/>.</summary>
    /// <param name="id">Its id.</param>
    /// <returns>The animal, or null.</returns>
    public Animal GetAnimal(uint id) => id < Animals.Count ? Animals[(int)id] : null;

    /// <summary>
    /// Where the player may move from <paramref name="from"/> to <paramref name="to"/> in the current phase, at the
    /// current altitude: only the obstacles whose tops are above the player's feet block (<see cref="Blocking"/>);
    /// the outer boundary always holds.
    /// </summary>
    /// <param name="from">Where the head is.</param>
    /// <param name="to">Where it wants to go.</param>
    /// <returns>Where it may go.</returns>
    public Vector3 Constrain(Vector3 from, Vector3 to)
    {
        UpdateBlocking();
        if (Phase.Kind == PhaseKind.Temple)
        {
            return Forest.ConstrainInTemple(from, to, Blocking.Walls);
        }
        return Forest.Constrain(from, to, Blocking.Colliders);
    }

    /// <summary>The walls of the temple the player is at (null: not at a temple, or its walls not known yet).</summary>
    public Walls CurrentWalls => Phase.Kind == PhaseKind.Temple && TempleWalls is (Temple t, Walls w) && t == Phase.Temple ? w : null;

    /// <summary>
    /// Where a player coming down at <paramref name="p"/> stops: the top of the tallest obstacle whose footprint
    /// holds them (a collider's radius plus the player's, or a blocked wall cell under their body) and whose top is
    /// not above <paramref name="altitude"/>; 0 (the ground) over clear ground.
    /// </summary>
    /// <param name="p">The player's place (x, z).</param>
    /// <param name="altitude">The player's feet above the ground, metres.</param>
    /// <returns>Metres above the ground.</returns>
    public float SupportAt(Vector2 p, float altitude)
    {
        if (Phase.Kind == PhaseKind.Temple)
        {
            return CurrentWalls?.SupportAt(p, WorldConstants.PlayerRadius, altitude) ?? 0f;
        }
        return Forest.SupportAt(p, altitude);
    }

    /// <summary>Brings <see cref="Blocking"/> up to date with the altitude and the level.</summary>
    private void UpdateBlocking()
    {
        if (Phase.Kind == PhaseKind.Temple)
        {
            Blocking.Update(Flight.Altitude, Array.Empty<Collider>(), CurrentWalls);
        }
        else
        {
            Blocking.Update(Flight.Altitude, Forest.Colliders, null);
        }
    }

    /// <summary>Starts over: a new forest (the next seed), score 0, back at the start.</summary>
    public void Restart()
    {
        ulong seed = new Rng(Options.Seed).NextU64() % 1_000_000UL;
        var stats = new Stats { Restarts = Stats.Restarts + 1 };
        List<GameEvent> events = TakeEvents();
        // (The flight's counters go on over the session; Init puts the player on the ground.)
        (Temple, Walls)? walls = TempleWalls;
        Init(Options with { Seed = seed, StartScore = 0 });
        Stats = stats;
        TempleWalls = walls;
        UpdateBlocking();
        events.Add(new GameEvent.Restarted(seed));
        events.AddRange(_events);
        _events = events;
    }

    /// <summary>The menu opened: the world pauses (RESUME highlighted).</summary>
    public void OpenMenu()
    {
        if (MenuOpen)
        {
            return;
        }
        MenuOpen = true;
        MenuSelected = MenuItem.Resume;
        _events.Add(new GameEvent.MenuOpened());
    }

    /// <summary>The menu's highlight moved to <paramref name="item"/>.</summary>
    /// <param name="item">The entry highlighted now.</param>
    public void MoveMenu(MenuItem item)
    {
        if (!MenuOpen || item == MenuSelected)
        {
            return;
        }
        MenuSelected = item;
        _events.Add(new GameEvent.MenuMoved(item));
    }

    /// <summary>
    /// An entry was chosen. RESTART starts a new forest and QUIT ends the game (both close the
    /// menu without a closing sound, as choosing them always did); RECENTRE and REALIGN close it and
    /// are recorded (the VR library does them); RESUME waits for the menu's closing.
    /// </summary>
    /// <param name="item">The entry chosen.</param>
    public void ChooseMenuItem(MenuItem item)
    {
        if (!MenuOpen)
        {
            return;
        }
        switch (item)
        {
            case MenuItem.Recentre:
                MenuOpen = false;
                _events.Add(new GameEvent.MenuClosed());
                _events.Add(new GameEvent.RecentreRequested());
                break;
            case MenuItem.Realign:
                MenuOpen = false;
                _events.Add(new GameEvent.MenuClosed());
                _events.Add(new GameEvent.RealignRequested());
                break;
            case MenuItem.Restart:
                Restart();
                break;
            case MenuItem.Quit:
                MenuOpen = false;
                _events.Add(new GameEvent.Quit());
                break;
        }
    }

    /// <summary>The menu closed (a tap, a second hold, RESUME): the world goes on.</summary>
    public void CloseMenu()
    {
        if (!MenuOpen)
        {
            return;
        }
        MenuOpen = false;
        _events.Add(new GameEvent.MenuClosed());
    }

    /// <summary>Advances the game by one frame.</summary>
    /// <param name="input">What the application measured this frame.</param>
    public void Step(in FrameIn input)
    {
        _onHold = input.OnHold;
        if (Paused || _onHold)
        {
            // (The world waits; a flight under way eases to a stop - a drop lands - instead of stopping dead.)
            StepFlight(input.Player, input.Dt, false);
            UpdateBlocking();
            return;
        }
        float dt = input.Dt;
        Stats s = Stats;
        s.Played += dt;
        Stats = s;
        Player player = input.Player;
        Vector3 head = player.Head.Position;
        float gaze = player.GazeHeading();
        // Triggers, with hysteresis per hand.
        GameRules rules = Options.Rules;
        for (int i = 0; i < 2; i++)
        {
            HandState h = player.Hands[i];
            float pull = h.Present ? h.Trigger : 0f;
            ref bool latch = ref (i == 0 ? ref _latchLeft : ref _latchRight);
            if (pull >= rules.TriggerHeld)
            {
                latch = true;
            }
            else if (pull < rules.TriggerReleased)
            {
                latch = false;
            }
        }
        BothTriggers = _latchLeft && _latchRight;
        switch (Phase.Kind)
        {
            case PhaseKind.Forest:
                StepForest(player, dt, head, gaze);
                break;
            case PhaseKind.Transport:
            {
                float t = Phase.T + dt;
                Temple temple = Phase.Temple;
                if (t >= TransportTime)
                {
                    Phase = Phase.AtTemple(temple, 0f);
                    _events.Add(new GameEvent.TempleArrived(temple));
                }
                else
                {
                    if (t >= TransportTime * 0.5f && t - dt < TransportTime * 0.5f)
                    {
                        // At the darkest point of the fade the player is moved - onto the ground, whatever
                        // the altitude they won at (the fade itself happened where they were).
                        Flight.Land();
                        _events.Add(new GameEvent.Teleport(WorldConstants.TempleArrival, 0f));
                    }
                    Phase = Phase.Transport(t, temple);
                }
                break;
            }
            case PhaseKind.Temple:
                Phase = Phase.AtTemple(Phase.Temple, Phase.T + dt);
                break;
        }
        StepFlight(player, dt, Phase.Kind != PhaseKind.Transport);
        UpdateBlocking();
    }

    /// <summary>The nearest present animal near enough below <paramref name="head"/> to be picked up from the ground (horizontally).</summary>
    private uint? AnimalWithin(Vector3 head, in GameRules rules)
    {
        uint? nearest = null;
        float best = float.MaxValue;
        foreach (Animal a in Animals)
        {
            if (!a.Present || a.Activity.Kind == ActivityKind.Held)
            {
                continue;
            }
            float d = Glam.Length(new Vector2(a.Position.X - head.X, a.Position.Z - head.Z));
            if (d <= rules.PickReach + a.Species.Length() * 0.5f + 0.4f && d < best)
            {
                best = d;
                nearest = a.Id;
            }
        }
        return nearest;
    }

    /// <summary>
    /// The flight: the LEFT grip button rises, the RIGHT comes down, both drop; coming down stops on what is
    /// beneath the player's head. Without <paramref name="buttons"/> (the menu open, a REALIGN, the transport) the
    /// grip buttons do nothing and a flight under way eases to a stop.
    /// </summary>
    private void StepFlight(in Player player, float dt, bool buttons)
    {
        GameRules rules = Options.Rules;
        bool rise = buttons && player.Hands[0].Present && player.Hands[0].Grip;
        bool descend = buttons && player.Hands[1].Present && player.Hands[1].Grip;
        Vector3 head = player.Head.Position;
        float support = SupportAt(new Vector2(head.X, head.Z), Flight.Altitude);
        if (Flight.Step(dt, rise, descend, support, rules) is FlightEvent e)
        {
            _events.Add(new GameEvent.Flew(e, Flight.Altitude));
        }
    }

    private void StepForest(Player player, float dt, Vector3 head, float gaze)
    {
        GameRules rules = Options.Rules;
        for (int i = 0; i < Animals.Count; i++)
        {
            if (Animals[i].Update(dt, Forest))
            {
                Animal a = Animals[i];
                _events.Add(new GameEvent.Call(a.Id, a.Species, a.BodyCenter));
            }
        }
        switch (Avian.Update(dt, head, gaze, player.Altitude))
        {
            case AvianEvent.Descending:
                _events.Add(new GameEvent.AvianComing());
                break;
            case AvianEvent.Arrived:
                _events.Add(new GameEvent.AvianArrived());
                break;
            case AvianEvent.OutOfSight:
                _events.Add(new GameEvent.AvianAway());
                break;
            case AvianEvent.Back:
                _events.Add(new GameEvent.AvianBack());
                break;
        }
        // How long both hands have been tracked (or not), to ride out tracking flicker.
        if (player.HandsTracked())
        {
            _trackedFor += dt;
            _untrackedFor = 0f;
        }
        else
        {
            _untrackedFor += dt;
            _trackedFor = 0f;
        }
        if (_trackedFor >= HandsTrackedAfter)
        {
            _handsSteady = true;
        }
        else if (_untrackedFor >= HandsLostAfter)
        {
            _handsSteady = false;
        }
        if (Held is Held held)
        {
            // Between the hands while they are steadily tracked, else in front of the chest;
            // smoothed, so tracking flicker moves it gently.
            Player targetPlayer = player;
            if (!(_handsSteady && player.HandsTracked()))
            {
                targetPlayer.Hands[0].Tracked = false;
                targetPlayer.Hands[1].Tracked = false;
            }
            Vector3 target = _handsSteady && !player.HandsTracked()
                ? _heldPoint ?? Interaction.HeldPosition(targetPlayer)
                : Interaction.HeldPosition(targetPlayer);
            Vector3 at = _heldPoint is Vector3 hp ? hp + (target - hp) * (1f - MathF.Exp(-dt / HeldSmoothing)) : target;
            _heldPoint = at;
            Animal animal = Animals[(int)held.Id];
            animal.Position = at;
            animal.Heading = gaze + MathF.PI / 2f;
            CanGive = Avian.Ready && Interaction.CanGive(player, at, Avian.Position, rules);
            bool released = !_latchLeft || !_latchRight;
            held = held with { ReleasedFor = released ? held.ReleasedFor + dt : 0f };
            Held = held;
            if (held.ReleasedFor >= rules.ReleaseTime)
            {
                Held = null;
                _heldPoint = null;
                if (CanGive)
                {
                    Species species = animal.Species;
                    animal.Activity = Activity.Gone;
                    Avian.Take(held.Id);
                    uint points = species.Points();
                    Score += points;
                    Stats st = Stats;
                    st.HandedOver += 1;
                    Stats = st;
                    LastPoints = (species, points, Stats.Played);
                    _events.Add(new GameEvent.HandedOver(held.Id, species, points, Score));
                    if (Score >= WinScore && WonFor == null)
                    {
                        WonFor = 0f;
                        _events.Add(new GameEvent.Won(Score));
                    }
                }
                else
                {
                    var forward = new Vector3(-MathF.Sin(gaze), 0f, -MathF.Cos(gaze));
                    Vector3 spot = new Vector3(head.X, 0f, head.Z) + forward * 0.6f;
                    animal.SetDown(spot, gaze + MathF.PI, Forest);
                    Avian.Want(false);
                    Stats st = Stats;
                    st.SetDown += 1;
                    Stats = st;
                    _events.Add(new GameEvent.SetDown(held.Id));
                }
                CanGive = false;
            }
        }
        else
        {
            CanGive = false;
            // The nearest animal within reach.
            (uint Id, Reach Reach, float Distance)? best = null;
            foreach (Animal a in Animals)
            {
                if (!a.Present)
                {
                    continue;
                }
                Reach r = Interaction.ReachOf(player, a, rules);
                if (r == Reach.Far)
                {
                    continue;
                }
                float d = Glam.Length(new Vector2(a.Position.X - head.X, a.Position.Z - head.Z));
                if (best is not (uint, Reach br, float bd) || r > br || (r == br && d < bd))
                {
                    best = (a.Id, r, d);
                }
            }
            uint? previous = Candidate?.Id;
            Candidate = best is (uint bid, Reach brr, float) ? (bid, brr) : null;
            AnimalBelow = player.OnGround(rules) ? null : AnimalWithin(head, rules);
            if (Candidate is (uint id, Reach) && previous != id)
            {
                _events.Add(new GameEvent.InReach(id));
            }
            if (Candidate is (uint cid, Reach.Ready) && BothTriggers && WonFor == null)
            {
                Animal a = Animals[(int)cid];
                a.Activity = Activity.Held;
                Held = new Held(cid, 0f);
                Candidate = null;
                Avian.Want(true);
                Stats st = Stats;
                st.PickedUp += 1;
                Stats = st;
                _events.Add(new GameEvent.PickedUp(cid, a.Species));
            }
        }
        if (Held != null)
        {
            AnimalBelow = null;
        }
        if (WonFor is float w)
        {
            w += dt;
            WonFor = w;
            if (w >= WinPause)
            {
                Temple temple = DestinedTemple;
                Phase = Phase.Transport(0f, temple);
                _events.Add(new GameEvent.TransportStarted(temple));
            }
        }
    }
}
