using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.Present;
using ForestGame.Rules.Present;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using GamePose = ForestGame.Rules.Maths.Pose;

namespace ForestGame.App;

/// <summary>
/// The game as an application of the VR library: each update the frame's snapshot (head and
/// controllers, already in the world) and the library's events go into the rules; what the rules
/// ask for comes back out as scene commands, panels, walking permissions and sounds. Everything an
/// update changes is sent in one batch by its caller (<see cref="GameSession"/>).
/// </summary>
/// <remarks>
/// The library itself runs the controllers' activation, the hold-MENU menu, the walking with the
/// thumbsticks inside the walk area this class supplies, and the drawing; the game is never on
/// the frame path, so a late update costs the game a late update, never a missed refresh.
/// </remarks>
public sealed class ForestApp
{
    /// <summary>The application's own menu entry ids (the built-ins are the library's negative ids).</summary>
    public const int RestartId = 0;

    /// <summary>The QUIT entry's id.</summary>
    public const int QuitId = 1;

    private readonly VrSession _vr;
    private readonly GameSetup _setup;
    private readonly Presenter _presenter = new Presenter();
    private readonly Action<string> _say;
    private readonly List<double> _updateMicros = new List<double>();
    private readonly List<double> _simMicros = new List<double>();
    private readonly bool[] _everConnected = new bool[2];
    private bool? _locomotionOn;
    private (bool Temple, ulong Seed, Temple Which, bool Walls)? _walkArea;
    private int _walkAreaVersion;
    private double _walkAreaSentAt;
    private float _altitudeSent;
    private float _vignetteSent;

    /// <summary>The game with its <paramref name="visuals"/>, <paramref name="sounds"/> and <paramref name="hud"/> in <paramref name="vr"/>.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="setup">How the game is set up.</param>
    /// <param name="visuals">The visuals.</param>
    /// <param name="sounds">The sounds.</param>
    /// <param name="hud">The heads-up display.</param>
    /// <param name="say">Where the game's lines go (the session log).</param>
    public ForestApp(VrSession vr, GameSetup setup, SceneVisuals visuals, ISounds sounds, Hud hud, Action<string> say)
    {
        _vr = vr ?? throw new ArgumentNullException(nameof(vr));
        _setup = setup ?? throw new ArgumentNullException(nameof(setup));
        Visuals = visuals ?? throw new ArgumentNullException(nameof(visuals));
        Sounds = sounds ?? throw new ArgumentNullException(nameof(sounds));
        Hud = hud ?? throw new ArgumentNullException(nameof(hud));
        _say = say ?? (_ => { });
        GameSettings s = setup.Settings;
        Volume = s.Volume;
        sounds.SetVolume(GameSettings.VolumeGain(s.Volume));
        Game = new Game(new GameOptions(setup.Seed, setup.StartScore, setup.Temple, s.Rules()));
    }

    /// <summary>The rules.</summary>
    public Game Game { get; }

    /// <summary>The visuals.</summary>
    public SceneVisuals Visuals { get; }

    /// <summary>The sounds.</summary>
    public ISounds Sounds { get; }

    /// <summary>The heads-up display.</summary>
    public Hud Hud { get; }

    /// <summary>The newest snapshot.</summary>
    public FrameInput Input { get; private set; }

    /// <summary>
    /// Seconds since the game's first update (the session's clock started earlier, while the
    /// models loaded): the game's own clock for its messages, the controls' time and the log.
    /// </summary>
    public double GameTime { get; private set; }

    private double? _firstTime;
    private double? _heldSince;
    private bool _diagnosticWon;
    private double _lastTime;

    /// <summary>The game's events of the newest update.</summary>
    public IReadOnlyList<GameEvent> LastEvents { get; private set; } = Array.Empty<GameEvent>();

    /// <summary>Every event but animal calls, with the game time it happened.</summary>
    public List<(double Time, GameEvent Event)> Log { get; } = new List<(double, GameEvent)>();

    /// <summary>Snap turns made.</summary>
    public int SnapTurns { get; private set; }

    /// <summary>Metres walked with the stick.</summary>
    public float Walked { get; private set; }

    /// <summary>Controller alignments by a menu tap.</summary>
    public int Aligned { get; private set; }

    /// <summary>Menu taps refused (the controller not seen held where it is shown).</summary>
    public int RefusedTaps { get; private set; }

    /// <summary>Headings set by HOLD TO STRAIGHTEN (or on a controller's return).</summary>
    public int Straightened { get; private set; }

    /// <summary>Recentres seen.</summary>
    public int Recentred { get; private set; }

    /// <summary>Times the walk area was sent to the library (the level changed, or the obstacles that block at the altitude).</summary>
    public int WalkAreasSent { get; private set; }

    /// <summary>The comfort vignette the game asks for now (a fast drop), 0 to 1.</summary>
    public float FlightVignette { get; private set; }

    /// <summary>The sound volume step now.</summary>
    public byte Volume { get; private set; }

    /// <summary>QUIT was chosen, or the library is ending the session.</summary>
    public bool QuitAsked { get; private set; }

    /// <summary>The CPU time of each update so far, microseconds.</summary>
    public IReadOnlyList<double> UpdateMicros => _updateMicros;

    /// <summary>The rules' step alone, per update, microseconds.</summary>
    public IReadOnlyList<double> SimMicros => _simMicros;

    /// <summary>The menu's entries, top to bottom: the library's RESUME, REALIGN and RECENTRE, then the game's RESTART and QUIT.</summary>
    public static MenuEntry[] MenuEntries() => new[] { MenuEntry.Resume, MenuEntry.Realign, MenuEntry.Recentre, new MenuEntry(RestartId, MenuItem.Restart.Label()), new MenuEntry(QuitId, MenuItem.Quit.Label()) };

    /// <summary>The menu entry of a library entry id.</summary>
    /// <param name="id">The id.</param>
    /// <returns>The entry, or null for an unknown id.</returns>
    public static MenuItem? ItemOf(int id) => id switch
    {
        MenuEntry.ResumeId => MenuItem.Resume,
        MenuEntry.RealignId => MenuItem.Realign,
        MenuEntry.RecentreId => MenuItem.Recentre,
        RestartId => MenuItem.Restart,
        QuitId => MenuItem.Quit,
        _ => null,
    };

    /// <summary>Sets the library up for the game: the menu, walking, the eye height. Call once, before the first update.</summary>
    public void Start()
    {
        GameSettings s = _setup.Settings;
        _vr.Menu.SetEntries(MenuEntries());
        _vr.Menu.Title = MenuItems.Title;
        _vr.PlaySpace.CalibratedEyeHeight = s.EyeHeight;
        _vr.Locomotion.Settings = new LocomotionSettings(s.MovementSpeed, s.SnapAngle * MathF.PI / 180f, 0.25f, 0.6f, 0.15f, 0.7f, 0.35f);
        _vr.Locomotion.MoveHand = CodeBrix.WebGpu.VR.Hand.Left;
        _vr.Locomotion.TurnHand = CodeBrix.WebGpu.VR.Hand.Right;
        _vr.Locomotion.Vignette = s.Vignette;
        _vr.Locomotion.Enabled = false;
        _locomotionOn = false;
        // The world as it will be at the first update - the forest, the animals, the Avian, the
        // light, fog and sky, the heads-up display - so that it is built and warmed under the
        // library's loading display, and the first frame that shows it does not stall.
        _presenter.Sync(Game, Array.Empty<GameEvent>(), Visuals, Sounds, new Vector3(0f, s.EyeHeight, 0f), 0f);
        Visuals.Tick(0f);
        Hud.Update(Game, Walked, 0f, false);
    }

    private void Say(string line)
    {
        if (_setup.Verbose)
        {
            double t = GameTime;
            _say(string.Create(CultureInfo.InvariantCulture, $"[{t,7:0.0} s] {line}"));
        }
    }

    /// <summary>A one-line description of a game event for the log (null for animal calls, an animal coming within reach, the menu's highlight moving and teleports).</summary>
    /// <param name="e">The event.</param>
    /// <returns>The line, or null.</returns>
    public static string Describe(GameEvent e) => e switch
    {
        GameEvent.Call or GameEvent.InReach or GameEvent.MenuMoved or GameEvent.Teleport => null,
        GameEvent.PickedUp p => $"picked up a {p.Species.Name()}: the Avian is coming",
        GameEvent.SetDown => "animal set down; it wanders on",
        GameEvent.AvianComing => "the Avian descends",
        GameEvent.AvianArrived => "the Avian hovers in front of you: face Her and let go",
        GameEvent.HandedOver h => $"handed the {h.Species.Name()} to the Avian: +{h.Points}, score {h.Score}",
        GameEvent.AvianAway => "the Avian is out of sight",
        GameEvent.AvianBack => "the Avian is back in the sky",
        GameEvent.Won w => $"YOU WON with {w.Score} points!",
        GameEvent.TransportStarted t => $"transport to {t.Temple.Code()} {t.Temple.Name()}",
        GameEvent.TempleArrived t => $"arrived: {t.Temple.Code()} {t.Temple.Name()}",
        GameEvent.MenuOpened => "menu opened (game paused)",
        GameEvent.MenuClosed => "menu closed",
        GameEvent.Restarted r => $"new game: forest seed {r.Seed}, score 0",
        GameEvent.Quit => "QUIT chosen",
        GameEvent.RecentreRequested => "RECENTRE chosen",
        GameEvent.RealignRequested => "REALIGN chosen: both controllers parked again; the game waits until each is aligned by its menu tap",
        GameEvent.Flew f => f.What switch
        {
            FlightEvent.TookOff => "took off (left grip button: rise; right: descend; both: drop)",
            FlightEvent.DropStarted => string.Create(CultureInfo.InvariantCulture, $"drop from {f.Altitude:0.0} m (both grip buttons)"),
            FlightEvent.LandedOnTop => string.Create(CultureInfo.InvariantCulture, $"landed on a top {f.Altitude:0.0} m up: resting there until you walk clear"),
            FlightEvent.LandedOnGround => "landed on the ground",
            _ => string.Create(CultureInfo.InvariantCulture, $"at the ceiling, {f.Altitude:0} m up"),
        },
        _ => e.ToString(),
    };

    private static string HandName(VrEvent e) => e.Hand switch
    {
        CodeBrix.WebGpu.VR.Hand.Left => "left",
        CodeBrix.WebGpu.VR.Hand.Right => "right",
        _ => "a",
    };

    /// <summary>The library's events of this update: what the game counts, plays and passes on.</summary>
    private void HandleLibraryEvents(IReadOnlyList<VrEvent> events, FrameInput input)
    {
        foreach (VrEvent e in events)
        {
            switch (e.Kind)
            {
                case VrEventKind.Recentred:
                    Recentred++;
                    Say(string.Create(CultureInfo.InvariantCulture, $"recentred: straight ahead is where you look; eye height re-calibrated, altitude kept ({input.PlaySpace.Altitude:0.0} m)"));
                    break;
                case VrEventKind.VolumeUp:
                case VrEventKind.VolumeDown:
                    bool up = e.Kind == VrEventKind.VolumeUp;
                    Volume = up ? (byte)Math.Min(Volume + 1, GameSettings.VolumeSteps) : (byte)Math.Max(Volume - 1, 0);
                    Sounds.SetVolume(GameSettings.VolumeGain(Volume));
                    Sounds.PlayCue(CueKind.Volume, null);
                    Hud.ShowVolume(Volume, (float)GameTime);
                    Say($"sound volume {Volume} of {GameSettings.VolumeSteps}");
                    if (_setup.SettingsFile != null)
                    {
                        try
                        {
                            GameSettings.SaveVolume(_setup.SettingsFile, Volume);
                        }
                        catch (Exception ex) when (ex is System.IO.IOException or UnauthorizedAccessException or System.Text.Json.JsonException)
                        {
                            Say("volume not saved: " + ex.Message);
                        }
                    }
                    break;
                case VrEventKind.Aligned:
                    Aligned++;
                    Say($"{HandName(e)} controller aligned (menu tap)");
                    break;
                case VrEventKind.Straightened:
                    // HOLD TO STRAIGHTEN: a small confirmation (a soft tone; the library flashes
                    // the controller's plate green).
                    Straightened++;
                    Sounds.PlayCue(CueKind.Straightened, null);
                    break;
                case VrEventKind.StraightenedOnReturn:
                    // Automatic (the player did nothing): the plate's brief flash only, no sound.
                    Straightened++;
                    break;
                case VrEventKind.TapRefused:
                    // The menu button alignment rule: a refused tap changes nothing; the library
                    // says large and central what to change; the game sounds a low tone.
                    RefusedTaps++;
                    Sounds.PlayCue(CueKind.Refused, null);
                    Say($"{HandName(e)} controller's menu tap refused: {e.Text}");
                    break;
                case VrEventKind.MenuOpened:
                    Game.OpenMenu();
                    break;
                case VrEventKind.MenuMoved:
                    if (ItemOf(e.Int0) is MenuItem moved)
                    {
                        Game.MoveMenu(moved);
                    }
                    break;
                case VrEventKind.MenuChosen:
                    if (ItemOf(e.Int0) is MenuItem chosen)
                    {
                        Game.ChooseMenuItem(chosen);
                    }
                    break;
                case VrEventKind.MenuClosed:
                    Game.CloseMenu();
                    break;
                case VrEventKind.RealignFinished:
                    Say("both controllers aligned again: the game goes on");
                    break;
                case VrEventKind.ControllerConnected:
                    Say($"{HandName(e)} controller connected");
                    break;
                case VrEventKind.ControllerLost:
                    Say($"{HandName(e)} controller's connection lost");
                    break;
                case VrEventKind.ControllerNotice:
                case VrEventKind.AlignFailed:
                case VrEventKind.GraphicsError:
                case VrEventKind.ResourceFailed:
                case VrEventKind.HeadPositionLost:
                case VrEventKind.HeadPositionRegained:
                case VrEventKind.PutOn:
                case VrEventKind.TakenOff:
                    Say(e.Kind + (string.IsNullOrEmpty(e.Text) ? string.Empty : ": " + e.Text));
                    break;
                case VrEventKind.Log:
                    _say(e.Text);
                    break;
                case VrEventKind.Stopping:
                    Say("the library is ending the session: " + e.Text);
                    QuitAsked = true;
                    break;
            }
        }
    }

    /// <summary>The rules' view of the player: the head and each ready controller, in the world.</summary>
    private Player PlayerOf(FrameInput input)
    {
        var hands = new HandPair();
        for (int i = 0; i < 2; i++)
        {
            HandInput h = input.Hands[i];
            var state = new HandState
            {
                Present = h.Status is HandStatus.Parked or HandStatus.Ready,
                Position = h.Status == HandStatus.Ready && h.HasPose ? h.Pose.Position : null,
                Tracked = h.PositionTracked && h.Status == HandStatus.Ready,
                Trigger = h.Trigger,
                // (The grip button is on or off on these controllers; only a controller in the hand counts.)
                Grip = h.Status == HandStatus.Ready && h.Held(ControllerButtons.Grip),
            };
            hands[i] = state;
        }
        return new Player
        {
            Head = new GamePose(input.Head.Orientation, input.Head.Position),
            HeadTracked = input.HeadPositionTracked,
            EyeHeight = _setup.Settings.EyeHeight,
            // (The altitude the frame was drawn at: the head above is that far up too.)
            Altitude = input.PlaySpace.Altitude,
            Hands = hands,
        };
    }

    /// <summary>
    /// Where the head may go now, for the library's walking: the forest's trunks, boulders and
    /// logs and its edge, or a temple's grounds and (once found) its walls and columns - only the
    /// obstacles whose tops are above the player's feet (<see cref="Game.Blocking"/>). Sent when
    /// the level changes, the walls arrive, or the set of obstacles that block at the altitude
    /// changes (with hysteresis: not every frame): at once when an obstacle starts blocking, at
    /// most every <see cref="WalkAreaLettingGoSeconds"/> when obstacles only stop blocking (rising
    /// through a forest lets go of a top every few centimetres; keeping one a moment longer is safe).
    /// </summary>
    private void UpdateWalkArea()
    {
        bool temple = Game.Phase.Kind == PhaseKind.Temple;
        Walls walls = Game.CurrentWalls;
        var want = (temple, Game.Forest.Seed, Game.Phase.Temple, walls != null);
        Blocking blocking = Game.Blocking;
        bool level = _walkArea != want;
        bool urgent = blocking.AddedVersion > _walkAreaVersion;
        bool due = blocking.Version != _walkAreaVersion && GameTime - _walkAreaSentAt >= WalkAreaLettingGoSeconds;
        if (!level && !urgent && !due)
        {
            return;
        }
        _walkArea = want;
        _walkAreaVersion = blocking.Version;
        _walkAreaSentAt = GameTime;
        _vr.Locomotion.WalkArea = WalkAreaOf(Game, blocking.Walls);
        WalkAreasSent++;
    }

    /// <summary>The shortest time between two walk areas that only let obstacles go, seconds.</summary>
    public const double WalkAreaLettingGoSeconds = 0.25;

    /// <summary>
    /// The walk area of the game's current place at the player's altitude: the boundary, and the colliders
    /// (forest) or wall cells (temple) that block there (<see cref="Game.Blocking"/>).
    /// </summary>
    /// <param name="game">The game.</param>
    /// <param name="walls">The temple's walls that block now (null: none known).</param>
    /// <returns>The walk area.</returns>
    public static WalkArea WalkAreaOf(Game game, Walls walls)
    {
        var area = new WalkArea { BodyRadius = WorldConstants.PlayerRadius };
        if (game.Phase.Kind == PhaseKind.Temple)
        {
            area.Bounds = WalkBounds.Circle(WorldConstants.TempleBounds);
            if (walls != null && walls.Width > 0 && walls.Depth > 0)
            {
                var grid = new WalkGrid(walls.Origin, walls.Cell, walls.Width, walls.Depth);
                for (int z = 0; z < walls.Depth; z++)
                {
                    for (int x = 0; x < walls.Width; x++)
                    {
                        grid.Blocked[z * walls.Width + x] = walls.IsBlocked(x, z);
                    }
                }
                area.Grid = grid;
            }
        }
        else
        {
            area.Bounds = WalkBounds.Square(WorldConstants.ForestHalf - WorldConstants.EdgeMargin);
            foreach (Collider c in game.Blocking.Colliders)
            {
                area.Colliders.Add(new WalkCollider(c.Center, c.Radius));
            }
        }
        return area;
    }

    /// <summary>
    /// The comfort vignette of the flight: on during a fast drop (growing from the descending speed to
    /// full at half the drop's speed, so it eases in and out with it); with the comfort setting
    /// <c>vignette</c> on, also while rising or descending, by the speed.
    /// </summary>
    /// <param name="flight">The flight.</param>
    /// <param name="rules">The speeds.</param>
    /// <param name="comfort">The comfort vignette setting.</param>
    /// <returns>0 to 1.</returns>
    public static float VignetteOf(Flight flight, in GameRules rules, bool comfort)
    {
        float down = -flight.Speed;
        float drop = flight.Dropping || down > rules.DescendSpeed
            ? Math.Clamp((down - rules.DescendSpeed) / MathF.Max(rules.DropSpeed * 0.5f - rules.DescendSpeed, 0.1f), 0f, 1f)
            : 0f;
        float moving = comfort ? Math.Clamp(MathF.Abs(flight.Speed) / MathF.Max(MathF.Max(rules.RiseSpeed, rules.DescendSpeed), 0.1f), 0f, 1f) : 0f;
        return MathF.Max(drop, moving);
    }

    /// <summary>
    /// Whether the library's central plate is up for the controllers (a controller waits for its
    /// menu tap, or one that was in use lost its link): the game's controls wait for it.
    /// </summary>
    private bool ActivationShowing(FrameInput input)
    {
        bool showing = false;
        for (int i = 0; i < 2; i++)
        {
            HandInput h = input.Hands[i];
            if (h.Status is HandStatus.Parked or HandStatus.Ready && !h.Silent)
            {
                _everConnected[i] = true;
            }
            showing |= h.Status == HandStatus.Parked;
            showing |= _everConnected[i] && (h.Status is HandStatus.Absent or HandStatus.Calibrating || h.Silent);
        }
        return showing;
    }

    /// <summary>One update: the library's events, the rules' step, and what follows from it.</summary>
    /// <param name="input">The frame's snapshot.</param>
    /// <param name="events">The library's events since the last update.</param>
    public void Update(FrameInput input, IReadOnlyList<VrEvent> events)
    {
        var begun = Stopwatch.StartNew();
        Input = input;
        _firstTime ??= input.Time;
        // The time held under the loading display does not count: the game goes on from where it
        // was, one frame later.
        if (_heldSince is double since)
        {
            _firstTime += input.Time - since - input.Dt;
            _heldSince = null;
        }
        GameTime = input.Time - _firstTime.Value;
        _lastTime = input.Time;
        float dt = input.Dt;
        HandleLibraryEvents(events, input);
        if (_setup.DiagnosticWinAt is double winAt && GameTime >= winAt && !_diagnosticWon)
        {
            _diagnosticWon = true;
            Say(string.Create(CultureInfo.InvariantCulture, $"diagnostic: the game is won now (--diagnostic-win-at {winAt:0.#})"));
            Game.DiagnosticWin();
        }
        Player player = PlayerOf(input);
        var frame = new FrameIn { Dt = dt, Player = player, OnHold = input.Realigning };
        var sim = Stopwatch.StartNew();
        Game.Step(frame);
        _simMicros.Add(sim.Elapsed.TotalMilliseconds * 1000.0);
        List<GameEvent> gameEvents = Game.TakeEvents();
        foreach (GameEvent e in gameEvents)
        {
            switch (e)
            {
                case GameEvent.Teleport t:
                    _vr.PlaySpace.PlaceHead(new Vector3(t.Position.X, 0f, t.Position.Z), t.Heading);
                    break;
                case GameEvent.Quit:
                    QuitAsked = true;
                    break;
            }
            if (Describe(e) is string line)
            {
                Say(line);
            }
            if (e is not GameEvent.Call)
            {
                Log.Add((GameTime, e));
            }
        }
        // The altitude: only the play space's height (native walking in the same frame is kept),
        // with the vignette of a fast drop; sent when they change.
        float altitude = Game.Flight.Altitude;
        if (altitude != _altitudeSent)
        {
            _vr.PlaySpace.Altitude = altitude;
            _altitudeSent = altitude;
        }
        FlightVignette = VignetteOf(Game.Flight, Game.Options.Rules, _setup.Settings.Vignette);
        if (MathF.Abs(FlightVignette - _vignetteSent) >= 0.02f || (FlightVignette == 0f && _vignetteSent != 0f))
        {
            _vr.Scene.Vignette = FlightVignette;
            _vignetteSent = FlightVignette;
        }
        // Walking: the library moves the head natively; the rules say when and where.
        bool mayMove = Game.MayMove;
        if (_locomotionOn != mayMove)
        {
            _vr.Locomotion.Enabled = mayMove;
            _locomotionOn = mayMove;
        }
        if (mayMove)
        {
            LocomotionStep step = input.Locomotion;
            if (step.Turned != 0f)
            {
                SnapTurns++;
            }
            float moved = step.Moved.Length();
            Walked += moved;
            Sounds.Footsteps(moved / MathF.Max(dt, 1e-3f));
        }
        _presenter.Sync(Game, gameEvents, Visuals, Sounds, input.Head.Position, dt);
        if (Visuals.TakeTempleWalls() is (Temple temple, Walls walls))
        {
            Say(string.Create(CultureInfo.InvariantCulture, $"{temple.Code()} walls and columns found from its geometry: {walls.BlockedCells} cells of {TempleWalls.Cell:0.00} m block walking"));
            Game.TempleWalls = (temple, walls);
        }
        UpdateWalkArea();
        Visuals.Tick((float)GameTime);
        Hud.Update(Game, Walked, (float)GameTime, ActivationShowing(input));
        Sounds.SetListener(new GamePose(input.Head.Orientation, input.Head.Position));
        Sounds.Update(dt);
        LastEvents = gameEvents;
        _updateMicros.Add(begun.Elapsed.TotalMilliseconds * 1000.0);
    }

    /// <summary>
    /// An update while the game is held under the library's loading display (the start, a temple
    /// loading on the transport's white): the library's events are handled (log lines, a session
    /// ending), the sounds follow the head and go on; the rules, the game's clock and the visuals
    /// wait.
    /// </summary>
    /// <param name="input">The frame's snapshot.</param>
    /// <param name="events">The library's events since the last update.</param>
    public void UpdateHeld(FrameInput input, IReadOnlyList<VrEvent> events)
    {
        Input = input;
        if (_firstTime.HasValue)
        {
            _heldSince ??= _lastTime;
        }
        HandleLibraryEvents(events, input);
        Sounds.SetListener(new GamePose(input.Head.Orientation, input.Head.Position));
        Sounds.Update(input.Dt);
    }

    /// <summary>The lines printed at the start.</summary>
    /// <returns>The lines.</returns>
    public IEnumerable<string> StartLines()
    {
        yield return $"forest game: seed {_setup.Seed}, start score {_setup.StartScore}, temple {(_setup.Temple is Temple t ? t.Code() : "at random")} (this game: {Game.DestinedTemple.Code()})";
        yield return $"visuals: {Visuals.Name}; sounds: {Sounds.Name}";
        yield return "visual quality: " + (Visuals.QualityLine ?? "placeholder boxes");
        yield return "comfort: " + _setup.Settings.Describe();
        yield return "heads-up display: " + _setup.Settings.Hud.Describe();
        yield return "flying: " + _setup.Settings.DescribeFlight();
        yield return "controls (also shown in the headset at the start):";
        foreach (string l in Hud.Controls.Split('\n'))
        {
            yield return "  " + l;
        }
        yield return "  (menu: hold the MENU button about 2 s until the ring is full; RESUME, REALIGN, RECENTRE, RESTART or QUIT)";
    }

    /// <summary>
    /// A coordinate with its sign and one decimal (+1.5, -0.3, +0.0). (A value that rounds to zero - also a negative
    /// zero - is "+0.0": the format "+0.0;-0.0" alone printed "-+0.0" for those.)
    /// </summary>
    /// <param name="value">Metres.</param>
    /// <returns>The text.</returns>
    public static string Signed(float value)
    {
        float rounded = MathF.Round(value, 1);
        return rounded == 0f ? "+0.0" : rounded.ToString("+0.0;-0.0", CultureInfo.InvariantCulture);
    }

    /// <summary>The once-a-second status lines: the game's state, the head, the controllers, the sounding animals and the sound.</summary>
    /// <returns>The lines.</returns>
    public IEnumerable<string> StatusLines()
    {
        FrameInput input = Input;
        if (input == null)
        {
            yield break;
        }
        Game g = Game;
        string phase = g.Phase.Kind switch
        {
            PhaseKind.Forest => "forest",
            PhaseKind.Transport => "to " + g.Phase.Temple.Code(),
            _ => "temple " + g.Phase.Temple.Code(),
        };
        Vector3 p = input.Head.Position;
        string held = g.Held is Held h && g.GetAnimal(h.Id) is Animal a ? a.Species.Name() : "nothing";
        int n = Math.Min(90, _updateMicros.Count);
        double update = n == 0 ? 0.0 : _updateMicros.Skip(_updateMicros.Count - n).Average();
        Flight f = g.Flight;
        yield return string.Create(CultureInfo.InvariantCulture,
            $"game: {phase}{(g.Paused ? " (menu open)" : string.Empty)}{(g.OnHold ? " (held for REALIGN)" : string.Empty)}, score {g.Score}, held {held}, Avian {g.Avian.State.Name}, head at ({Signed(p.X)}, {p.Y:0.00}, {Signed(p.Z)}) m, altitude {input.PlaySpace.Altitude:0.00} m ({f.State.ToString().ToLowerInvariant()}{(f.Support > 0f ? string.Create(CultureInfo.InvariantCulture, $", on a top {f.Support:0.0} m") : string.Empty)}, {g.Blocking.Count} of {g.Blocking.Total} obstacles block), update {update:0} us");
        string Hand(int i)
        {
            HandInput hi = input.Hands[i];
            string battery = hi.BatteryPercent >= 0 ? $", battery {hi.BatteryPercent} %" : string.Empty;
            return $"{(i == 0 ? "left" : "right")} {hi.Status.ToString().ToLowerInvariant()}{(hi.Status == HandStatus.Ready ? (hi.PositionTracked ? " (position tracked)" : " (rotation only)") : string.Empty)}{(hi.Silent ? " SILENT" : string.Empty)}{battery}";
        }
        yield return "controllers: " + Hand(0) + "; " + Hand(1);
        var heard = new List<string>();
        foreach (uint id in _presenter.Audible)
        {
            if (g.GetAnimal(id) is Animal animal)
            {
                heard.Add(string.Create(CultureInfo.InvariantCulture, $"{animal.Species.Name()} {Vector3.Distance(animal.Position, p):0} m"));
            }
        }
        yield return "animals sounding: " + (heard.Count == 0 ? "none" : string.Join(", ", heard));
        if (Sounds.StatusLine is string s)
        {
            yield return s;
        }
    }

    /// <summary>The summary lines at the end.</summary>
    /// <returns>The lines.</returns>
    public IEnumerable<string> SummaryLines()
    {
        int Count(Func<GameEvent, bool> f) => Log.Count(l => f(l.Event));
        yield return string.Create(CultureInfo.InvariantCulture,
            $"game: score now {Game.Score}; over the run {Count(e => e is GameEvent.PickedUp)} picked up, {Count(e => e is GameEvent.HandedOver)} handed over, {Count(e => e is GameEvent.SetDown)} set down, {Count(e => e is GameEvent.Won)} win(s), {Count(e => e is GameEvent.Restarted)} restart(s); {SnapTurns} snap turns, {Walked:0} m walked; {Aligned} menu-tap alignment(s), {RefusedTaps} refused tap(s), {Straightened} straightening(s), {Recentred} recentre(s)");
        Flight flight = Game.Flight;
        yield return string.Create(CultureInfo.InvariantCulture,
            $"flight: highest altitude {flight.Highest:0.0} m, {flight.AirSeconds:0.0} s in the air, {flight.Drops} drop(s), {Count(e => e is GameEvent.Flew { What: FlightEvent.LandedOnTop })} landing(s) on a top; walk area sent {WalkAreasSent} time(s)");
        if (TimeStats.Of(_updateMicros) is TimeStats u)
        {
            yield return "game update (events, rules, presentation, panels, sound), CPU: " + u.Describe("us");
        }
        if (TimeStats.Of(_simMicros) is TimeStats s)
        {
            yield return "rules step alone, CPU: " + s.Describe("us");
        }
        if (Hud.Pictures > 0)
        {
            yield return string.Create(CultureInfo.InvariantCulture, $"heads-up display pictures made: {Hud.Pictures} ({Hud.PictureMicros / Hud.Pictures:0} us each on average)");
        }
        foreach (string line in Visuals.SummaryLines)
        {
            yield return line;
        }
    }
}
