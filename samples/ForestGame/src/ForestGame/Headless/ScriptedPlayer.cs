using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Numerics;
using System.Text.Json;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Present;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;
using VrPose = CodeBrix.WebGpu.VR.Pose;

namespace ForestGame.Headless;

/// <summary>Which scripted session to run.</summary>
public enum Script
{
    /// <summary>Play to 100 points, the transport, a walk in the temple, then restart from the temple through the menu and quit through the menu.</summary>
    Playthrough,
    /// <summary>In the forest: two volume-up presses, a recentre by both Windows buttons, a cancelled hold, the menu opened (paused), closed by a tap, RECENTRE from the menu, a restart from the forest, and quit.</summary>
    Menu,
    /// <summary>The situations whose GPU time matters, ending inside the temple (start it with a high start score so that one hand-over wins).</summary>
    Measure,
    /// <summary>The forest places of <see cref="Measure"/> only.</summary>
    MeasureForest,
    /// <summary>
    /// Flying with the grip buttons (start it with a start score of 95 or more, so that the hand-over in the air
    /// wins): rise to the ceiling, walk up there, come down onto a treetop and rest, walk clear and come down,
    /// drop onto a treetop and to the ground, be blocked by a tree below its top and pass over it above, be refused
    /// a pick-up while hovering, pick an animal up on the ground and hand it to the Avian in the air (the win),
    /// arrive at the temple on the ground, recentre in the air there, and RESTART from the menu in the air.
    /// </summary>
    Fly,
}

/// <summary>What the scripted player asks for after a frame.</summary>
public enum StepKind
{
    /// <summary>Save the next frame's picture under a name, with a note of what it shows.</summary>
    Capture,
    /// <summary>The script has done what it set out to do.</summary>
    Finish,
    /// <summary>Something did not happen as it should: the session fails.</summary>
    Fail,
}

/// <summary>A request of the scripted player.</summary>
/// <param name="Kind">What.</param>
/// <param name="Name">The capture's name, or the failure's reason.</param>
/// <param name="Note">The capture's note.</param>
public readonly record struct ScriptStep(StepKind Kind, string Name, string Note = null);

/// <summary>
/// The scripted player of the Rust game's offscreen sessions, on a headless VR session: walks
/// with the stick, snap-turns, finds animals, leans down, pulls both triggers, waits for the
/// Avian, faces Her and lets go, until the game is won; walks in the temple; and uses the menu
/// (hold to fill the ring, cancel, open, restart, quit). The menu session also presses the
/// headset's volume-up button, recentres with both controllers' Windows buttons and with
/// RECENTRE in the menu, and closes the menu with a tap. The head and controllers are scripted in
/// room coordinates as the headset would report them, with stand-in hand positions (rotation-only
/// controllers), the right controller starting parked until a short MENU tap aligns it, and every
/// step's game state is checked.
/// </summary>
public sealed partial class ScriptedPlayer
{
    private enum Stage
    {
        Start, Seek, Lean, Carry, Release, Won, TempleWalk, HoldRing, MenuChooseRestart, AfterRestart, MenuOpenForQuit, PointQuit,
        CancelHold, OpenMenu, PausedCheck, TapClose, MenuRecentre, OpenForRestart, VolumeAndChord, Visit, TempleInside,
        FlyRise, FlyWalkHigh, FlyOntoTree, FlyWalkClear, FlyDropOntoTree, FlyDropToGround, FlyBlocked, FlyHoverOverAnimal, FlyTempleRecentre,
    }

    private enum Look
    {
        Round,
        Walk,
    }

    private sealed record Place(string Name, Vector3 At, float Heading, Look Look, float Swing, double Seconds);

    /// <summary>Seconds each forest place is measured.</summary>
    public const double VisitSeconds = 8.0;

    private const float Dt = 1f / 90f;

    private readonly Script _script;
    private readonly string _assets;
    private Stage _stage = Stage.Start;
    private double _since;
    private float _headYaw;
    private float _headPitch;
    private float _headY;
    private Vector2 _moveStick;
    private Vector2 _turnStick;
    private float _triggers;
    private bool _menuHeld;
    private float _menuStick;
    private Vector3? _pointAt;
    private uint? _target;
    private Vector3 _lastPosition;
    private double _stuckCheck;
    private double _detourUntil;
    private int _detours;
    private double _snapReadyAt;
    private List<Vector3> _frozen;
    private Vector3? _templeStart;
    private ulong? _restartSeed;
    private bool _rightAligned;
    private bool _alignTap;
    private int _volumePress;
    private bool _windows;
    private int _recentresBefore;
    private List<Place> _places = new List<Place>();
    private int _place;
    private (Vector3 At, float Heading)? _teleport;
    private (Vector3 Head, float Gaze)? _menuOpenedAt;
    private bool _wasPaused;

    /// <summary>A player for <paramref name="script"/>; <paramref name="assets"/> (may be null) holds the temples' interior viewpoints.</summary>
    /// <param name="script">The script.</param>
    /// <param name="assets">The asset folder.</param>
    public ScriptedPlayer(Script script, string assets)
    {
        _script = script;
        _assets = assets;
    }

    /// <summary>What happened, one line per stage change.</summary>
    public List<string> Log { get; } = new List<string>();

    /// <summary>The captures asked for, by name.</summary>
    public HashSet<string> Captured { get; } = new HashSet<string>();

    /// <summary>The situation being measured now (null: none).</summary>
    public string Situation { get; private set; }

    /// <summary>The script's name for <c>--script</c>.</summary>
    /// <param name="name">The name.</param>
    /// <returns>The script.</returns>
    public static Script Parse(string name) => name switch
    {
        "menu" => Script.Menu,
        "measure" => Script.Measure,
        "measure-forest" => Script.MeasureForest,
        "fly" => Script.Fly,
        _ => Script.Playthrough,
    };

    private VrPose HeadRoom() => new VrPose(Quaternion.CreateFromYawPitchRoll(_headYaw, _headPitch, 0f), new Vector3(0f, _headY, 0f));

    private void Go(Stage stage, double time, string why)
    {
        Log.Add(string.Create(CultureInfo.InvariantCulture, $"[{time,7:0.00} s] {_stage} -> {stage}: {why}"));
        _stage = stage;
        _since = time;
    }

    private void Capture(List<ScriptStep> o, string name, string note)
    {
        if (Captured.Add(name))
        {
            o.Add(new ScriptStep(StepKind.Capture, name, note));
        }
    }

    private static float HeadingBetween(Vector3 a, Vector3 b)
    {
        Vector3 d = b - a;
        return MathF.Atan2(-d.X, -d.Z);
    }

    /// <summary>Turns the head (and, for big turns, snap-turns) towards a world heading; returns how far off the gaze still is.</summary>
    private float Face(float want, PlaySpace space, double time)
    {
        float gaze = space.Yaw + _headYaw;
        float diff = Glam.WrapAngle(want - gaze);
        _turnStick = Vector2.Zero;
        float fifty = 50f * MathF.PI / 180f;
        if (MathF.Abs(diff) > fifty && time >= _snapReadyAt)
        {
            // Stick left turns left (positive yaw).
            _turnStick = new Vector2(-Glam.Signum(diff), 0f);
            _snapReadyAt = time + 0.4;
        }
        else if (MathF.Abs(diff) <= fifty)
        {
            _headYaw = Glam.WrapAngle(_headYaw + Math.Clamp(diff, -1.6f * Dt, 1.6f * Dt));
            // The head drifts back towards the body's front (as a person turning to look).
            if (MathF.Abs(_headYaw) > 0.4f && MathF.Abs(diff) < 0.1f)
            {
                _headYaw *= 1f - Dt;
            }
        }
        return diff;
    }

    /// <summary>
    /// The stand-in position of a controller held in <paramref name="side"/>'s hand (-1 left, +1
    /// right) with orientation <paramref name="q"/>, for a head at <paramref name="head"/>: the
    /// tracking crate's elbow model (elbow 19 cm to the side, 47 cm below and 5 cm in front of the
    /// eyes, forearm 38 cm, its yaw and pitch limited).
    /// </summary>
    /// <param name="side">-1 left, +1 right.</param>
    /// <param name="head">The head (room).</param>
    /// <param name="q">The controller's orientation (room).</param>
    /// <returns>Its position (room).</returns>
    public static Vector3 StandInPosition(float side, VrPose head, Quaternion q)
    {
        Quaternion heading = Glam.FromRotationY(Glam.YawOf(head.Orientation));
        Vector3 elbow = head.Position + Glam.Rotate(heading, new Vector3(0.19f * side, -0.47f, -0.05f));
        Vector3 forward = Glam.Rotate(q, -Vector3.UnitZ);
        Vector3 local = Glam.Rotate(Glam.Inverse(heading), forward);
        float horizontal = MathF.Sqrt(local.X * local.X + local.Z * local.Z);
        float pitch = Math.Clamp(MathF.Atan2(local.Y, horizontal), -45f * MathF.PI / 180f, 50f * MathF.PI / 180f);
        float yaw = horizontal > 0.2f ? MathF.Atan2(-local.X, -local.Z) : 0f;
        yaw = -side * Math.Clamp(-side * yaw, -20f * MathF.PI / 180f, 35f * MathF.PI / 180f);
        Vector3 direction = Glam.Rotate(heading, Glam.Rotate(Glam.FromEulerYxz(yaw, pitch, 0f), -Vector3.UnitZ));
        return elbow + direction * 0.38f;
    }

    private ScriptedHand HandOf(CodeBrix.WebGpu.VR.Hand hand, PlaySpace space)
    {
        VrPose head = HeadRoom();
        bool right = hand == CodeBrix.WebGpu.VR.Hand.Right;
        float side = right ? 1f : -1f;
        // Controllers held pointing a little down; raised away from the menu while the stick is
        // used in it.
        float pitch = _menuStick != 0f || _stage == Stage.MenuChooseRestart || _stage == Stage.MenuRecentre ? 0.7f : -0.35f;
        Quaternion q = Quaternion.CreateFromYawPitchRoll(_headYaw, pitch, 0f);
        if (right && _pointAt is Vector3 target)
        {
            // Aim the right controller's ray from its stand-in position at a world point.
            Vector3 roomTarget = space.PointToRoom(target);
            for (int k = 0; k < 6; k++)
            {
                Vector3 origin = StandInPosition(side, head, q);
                Vector3 d = Vector3.Normalize(roomTarget - origin);
                q = Quaternion.CreateFromYawPitchRoll(MathF.Atan2(-d.X, -d.Z), MathF.Asin(d.Y), 0f);
            }
        }
        Vector3 position = StandInPosition(side, head, q);
        var h = ScriptedHand.ReadyAt(new VrPose(q, position));
        if (right && !_rightAligned)
        {
            // Parked until its menu tap: hovering front-right, as the tracking crate shows it.
            Quaternion yaw = Quaternion.CreateFromAxisAngle(Vector3.UnitY, _headYaw);
            h.Status = HandStatus.Parked;
            h.PoseRoom = new VrPose(yaw * Quaternion.CreateFromAxisAngle(Vector3.UnitX, 0.17f), head.Position + Vector3.Transform(new Vector3(0.22f, -0.22f, -0.5f), yaw));
            h.Buttons = _alignTap ? ControllerButtons.Menu : ControllerButtons.None;
            return h;
        }
        h.Trigger = _triggers;
        h.Buttons = _windows ? ControllerButtons.System : ControllerButtons.None;
        // The grip buttons: the left one rises, the right one comes down.
        if (right ? _rightGrip : _leftGrip)
        {
            h.Buttons |= ControllerButtons.Grip;
        }
        if (!right)
        {
            h.Thumbstick = _moveStick;
            if (_menuHeld)
            {
                h.Buttons |= ControllerButtons.Menu;
            }
            if (_menuStick != 0f)
            {
                h.Thumbstick = new Vector2(0f, _menuStick);
            }
        }
        else
        {
            h.Thumbstick = _turnStick;
        }
        return h;
    }

    /// <summary>The scripted head and controllers for the next frame.</summary>
    /// <param name="space">The play space of the newest frame (the session's start before the first).</param>
    /// <returns>The frame.</returns>
    public ScriptedFrame Frame(PlaySpace space)
    {
        int volume = _volumePress;
        _volumePress = 0;
        var frame = new ScriptedFrame { HeadRoom = HeadRoom(), HeadPositionTracked = true, Volume = volume };
        frame.Left = HandOf(CodeBrix.WebGpu.VR.Hand.Left, space);
        frame.Right = HandOf(CodeBrix.WebGpu.VR.Hand.Right, space);
        if (_teleport is (Vector3 at, float heading))
        {
            frame.TeleportTo = new Vector2(at.X, at.Z);
            frame.TeleportHeading = heading;
            _teleport = null;
        }
        return frame;
    }

    /// <summary>The places of the forest to measure: the start clearing, the densest trees (looking round, then walking), along the first path, and another clearing.</summary>
    private static List<Place> ForestPlaces(Forest forest)
    {
        var places = new List<Place> { new Place("clearing", Vector3.Zero, 0f, Look.Round, 0f, VisitSeconds) };
        (int Count, Vector3 At) best = (0, Vector3.Zero);
        const float limit = WorldConstants.ForestHalf - 12f;
        for (float z = -limit; z <= limit; z += 2f)
        {
            for (float x = -limit; x <= limit; x += 2f)
            {
                var p = new Vector2(x, z);
                if (!forest.Blocked(p, WorldConstants.PlayerRadius + 0.3f))
                {
                    int n = forest.Trees.Count(t => Vector2.Distance(new Vector2(t.Position.X, t.Position.Z), p) < 12f);
                    if (n > best.Count)
                    {
                        best = (n, new Vector3(x, 0f, z));
                    }
                }
            }
        }
        places.Add(new Place("dense-trees", best.At, 0f, Look.Round, 0f, VisitSeconds));
        places.Add(new Place("dense-walk", best.At, 0.7f, Look.Walk, 0.3f, VisitSeconds));
        if (forest.Paths.Count > 0)
        {
            (Vector2 a, Vector2 b) = forest.Paths[0];
            Vector2 d = b - a;
            Vector2 at = a + d * 0.15f;
            places.Add(new Place("path", new Vector3(at.X, 0f, at.Y), MathF.Atan2(-d.X, -d.Y), Look.Walk, 0.25f, VisitSeconds));
        }
        if (forest.Clearings.Count > 1)
        {
            Clearing c = forest.Clearings[1];
            places.Add(new Place("other-clearing", new Vector3(c.Center.X, 0f, c.Center.Y), 0f, Look.Round, 0f, VisitSeconds));
        }
        return places;
    }

    /// <summary>Where to stand inside the temple and what to look at (the temple's own suggested interior camera and target, from its model-info.json).</summary>
    private (Vector3 At, Vector3 Target)? TempleInterior(Temple temple)
    {
        if (_assets == null)
        {
            return null;
        }
        string path = Path.Combine(_assets, "temples", GameAssets.TempleFolder(temple), "model-info.json");
        if (!File.Exists(path))
        {
            return null;
        }
        using JsonDocument doc = JsonDocument.Parse(File.ReadAllText(path));
        Vector3 V(string key)
        {
            JsonElement a = doc.RootElement.GetProperty(key);
            return new Vector3(a[0].GetSingle(), a[1].GetSingle(), a[2].GetSingle());
        }
        return (V("interior_camera_m"), V("interior_target_m"));
    }

    private static float MenuHold(FrameInput input) => MathF.Max(input.Hands[0].MenuHoldProgress, input.Hands[1].MenuHoldProgress);

    /// <summary>
    /// After a frame: checks what must hold, moves the script on, and says what to capture, when
    /// it is done, or what failed.
    /// </summary>
    /// <param name="time">The frame's time, seconds.</param>
    /// <param name="app">The game after its update.</param>
    /// <returns>The requests.</returns>
    public List<ScriptStep> After(double time, ForestApp app)
    {
        var o = new List<ScriptStep>();
        Game game = app.Game;
        FrameInput input = app.Input;
        PlaySpace space = input.PlaySpace;
        double t = time - _since;
        Vector3 head = input.Head.Position;
        void Fail(string why) => o.Add(new ScriptStep(StepKind.Fail, why));
        if ((input.Hands[0].Status != HandStatus.Ready || input.Hands[1].Status != HandStatus.Ready) && time > 1.5)
        {
            Fail("the controllers should be ready");
        }
        if (game.Paused && _moveStick != Vector2.Zero)
        {
            Fail("moving while the menu is open");
        }
        // Where the library put its menu: 2 m in front of the eyes at the opening, entries 0.42 m
        // apart from 0.52 m above eye level.
        if (game.Paused && !_wasPaused)
        {
            _menuOpenedAt = (head, PlaySpace.HeadingOf(input.Head.Orientation));
        }
        _wasPaused = game.Paused;
        switch (_stage)
        {
            case Stage.Start:
                // The right controller starts parked; a short menu tap aligns it.
                if (t > 0.3)
                {
                    Capture(o, "00-parked-controller", "the right controller is parked in front (striped), its menu button lit magenta with a yellow arrow bouncing above it, pointing down at it");
                }
                _alignTap = t >= 0.45 && t < 0.65;
                if (app.Log.Any(l => l.Event is GameEvent.Quit))
                {
                    Fail("quit at the start");
                }
                if (t > 0.9)
                {
                    _rightAligned = true;
                }
                if (t > 1.5)
                {
                    Capture(o, "01-start-controls", "the start: the controls summary in front (until the first step or 10 s), the small score SCORE 0 top right, both controllers in view; the forest, a clearing");
                    Stage next;
                    if (_script == Script.Menu)
                    {
                        next = Stage.VolumeAndChord;
                    }
                    else if (_script == Script.Fly)
                    {
                        next = Stage.FlyRise;
                    }
                    else if (_script is Script.Measure or Script.MeasureForest)
                    {
                        _places = ForestPlaces(game.Forest);
                        _place = 0;
                        _teleport = (_places[0].At, _places[0].Heading);
                        _headYaw = 0f;
                        next = Stage.Visit;
                    }
                    else
                    {
                        next = Stage.Seek;
                    }
                    Go(next, time, "start");
                }
                break;
            case Stage.Visit:
            {
                Place p = _places[_place];
                Situation = p.Name;
                _headPitch = 0f;
                _headY = 0f;
                _turnStick = Vector2.Zero;
                if (p.Look == Look.Round)
                {
                    _moveStick = Vector2.Zero;
                    _headYaw = Glam.WrapAngle((float)(t / p.Seconds * Math.Tau));
                }
                else
                {
                    _moveStick = new Vector2(0f, 1f);
                    _headYaw = p.Swing * MathF.Sin((float)t * 1.3f);
                }
                if (t > 1.0)
                {
                    Capture(o, "p-" + p.Name, string.Create(CultureInfo.InvariantCulture, $"measured situation '{p.Name}' at ({ForestApp.Signed(p.At.X)}, {ForestApp.Signed(p.At.Z)})"));
                }
                if (t > p.Seconds)
                {
                    _place++;
                    _headYaw = 0f;
                    _moveStick = Vector2.Zero;
                    if (_place < _places.Count)
                    {
                        Place next = _places[_place];
                        _teleport = (next.At, next.Heading);
                        Go(Stage.Visit, time, $"measured {p.Name}; next {next.Name}");
                    }
                    else if (_script == Script.MeasureForest)
                    {
                        o.Add(new ScriptStep(StepKind.Finish, null));
                    }
                    else
                    {
                        _teleport = (Vector3.Zero, 0f);
                        Situation = "seeking";
                        Go(Stage.Seek, time, "forest places measured; playing on to the hand-over");
                    }
                }
                break;
            }
            case Stage.Seek:
            {
                _headY = MathF.Min(_headY + 0.6f * Dt, 0f);
                _headPitch *= 0.9f;
                _triggers = 0f;
                Animal target = game.Animals.Where(a => a.Present && a.Activity.Kind != ActivityKind.Held).OrderBy(a => Vector3.Distance(a.Position, head)).FirstOrDefault();
                if (target == null)
                {
                    Fail("no animals left");
                    return o;
                }
                _target = target.Id;
                var to = new Vector3(target.Position.X - head.X, 0f, target.Position.Z - head.Z);
                float off = Face(HeadingBetween(head, target.Position), space, time);
                if (app.SnapTurns >= 1)
                {
                    Capture(o, "03-snap-turn", "just after a snap turn (right stick): the view turned 30 degrees about the head");
                }
                if (app.Walked > 3f)
                {
                    Capture(o, "02-walking", "walking with the left stick towards the nearest animal (on the forest floor ahead)");
                }
                if (time < _detourUntil)
                {
                    _moveStick = new Vector2(_detours % 2 == 0 ? 1f : -1f, -0.2f);
                }
                else if (to.Length() > 0.8f)
                {
                    _moveStick = MathF.Abs(off) < 0.45f ? new Vector2(0f, 1f) : Vector2.Zero;
                    if (time - _stuckCheck > 1.0)
                    {
                        if (_moveStick.Y > 0f && Vector3.Distance(head, _lastPosition) < 0.3f)
                        {
                            _detours++;
                            _detourUntil = time + 1.0 + 0.4 * (_detours % 3);
                        }
                        _lastPosition = head;
                        _stuckCheck = time;
                    }
                }
                else
                {
                    _moveStick = Vector2.Zero;
                    if (game.Candidate is (uint id, Reach.Near) && id == target.Id)
                    {
                        Capture(o, "04-animal-in-reach", "standing next to an animal: yellow ring round it and a yellow diamond above it; small message LEAN DOWN TO PICK UP under the score, top right");
                    }
                    Go(Stage.Lean, time, "next to the " + target.Species.Name());
                }
                if (t > 120.0)
                {
                    Fail("could not reach an animal in 2 minutes");
                }
                break;
            }
            case Stage.Lean:
                _moveStick = Vector2.Zero;
                _turnStick = Vector2.Zero;
                _headY = MathF.Max(_headY - 0.6f * Dt, -0.42f);
                _headPitch = MathF.Max(_headPitch - 1.2f * Dt, -0.65f);
                if (_target is uint tid && game.GetAnimal(tid) is Animal ta)
                {
                    Face(HeadingBetween(head, ta.Position), space, time);
                }
                if (game.Candidate is (uint, Reach.Ready))
                {
                    Capture(o, "05-lean-ready", "leaning down (head 40 cm lower): the animal's ring and diamond turn green; message PULL BOTH TRIGGERS top right");
                    _triggers = 1f;
                }
                if (game.Held != null)
                {
                    Capture(o, "06-picked-up", "both triggers held: the animal is lifted in front of the chest; message SHE IS COMING top right");
                    Go(Stage.Carry, time, "picked up");
                }
                else if (t > 4.0)
                {
                    _triggers = 0f;
                    Go(Stage.Seek, time, "could not pick up; trying again");
                }
                break;
            case Stage.Carry:
                _headY = MathF.Min(_headY + 0.5f * Dt, 0f);
                if (_script == Script.Fly)
                {
                    CarryUp(o, app, time);
                }
                if (_script == Script.Measure)
                {
                    Situation = game.Avian.State.Kind is AvianStateKind.Descending or AvianStateKind.Hovering ? "handover" : null;
                }
                if (game.Held == null)
                {
                    Fail("dropped the animal while carrying");
                }
                if (game.Avian.State.Kind == AvianStateKind.Descending)
                {
                    // Look up at Her.
                    Vector3 up = game.Avian.Position - head;
                    Face(HeadingBetween(head, game.Avian.Position), space, time);
                    _headPitch = Math.Clamp(MathF.Atan(up.Y / MathF.Max(new Vector3(up.X, 0f, up.Z).Length(), 0.1f)), -0.6f, 1f);
                    if (game.Avian.State.T > 1.2f)
                    {
                        Capture(o, "07-avian-descending", "holding the animal: the Avian (white wings, violet tips) comes down from the sky towards the player");
                    }
                }
                else if (game.Avian.State.Kind == AvianStateKind.Hovering)
                {
                    _headPitch *= 0.9f;
                    float off = Face(HeadingBetween(head, game.Avian.Position), space, time);
                    if (game.CanGive && MathF.Abs(off) < 0.2f && (_script != Script.Fly || input.PlaySpace.Altitude >= 14f))
                    {
                        Capture(o, "08-avian-hovering", "the Avian hovers in front at eye height, wings beating; message LET GO NOW TO GIVE IT top right");
                        _triggers = 0f;
                        Go(Stage.Release, time, "facing Her");
                    }
                }
                if (t > 30.0)
                {
                    Fail($"the hand-over did not happen in 30 s (Avian {game.Avian.State.Name})");
                }
                break;
            case Stage.Release:
                _leftGrip = false;
                foreach (GameEvent e in app.LastEvents)
                {
                    if (e is GameEvent.HandedOver h)
                    {
                        Log.Add(string.Create(CultureInfo.InvariantCulture, $"[{time,7:0.00} s] +{h.Points}, score {h.Score} (altitude {input.PlaySpace.Altitude:0.0} m)"));
                        if (_script == Script.Fly)
                        {
                            HandedOverInTheAir(o, app);
                        }
                    }
                }
                if (t > 0.3 && game.Held == null)
                {
                    Capture(o, "09-handed-over", "let go: the Avian takes the animal and flies off with it; message +POINTS and the species under the score");
                }
                if (t > 1.2)
                {
                    Capture(o, "10-points", "points scored: +N SPECIES under the small score top right (3 s); She carries the animal away");
                    if (game.WonFor != null)
                    {
                        Go(Stage.Won, time, "100 points");
                    }
                    else
                    {
                        Go(Stage.Seek, time, "next animal");
                    }
                }
                if (t > 3.0 && game.Held != null)
                {
                    Fail("the release did not hand the animal over");
                }
                break;
            case Stage.Won:
                _moveStick = Vector2.Zero;
                _turnStick = Vector2.Zero;
                _headPitch *= 0.9f;
                if (_script == Script.Measure)
                {
                    Situation = game.Phase.Kind == PhaseKind.Transport ? "transport" : "won";
                }
                switch (game.Phase.Kind)
                {
                    case PhaseKind.Forest:
                        Capture(o, "11-won", "100 points: message 100 POINTS! YOU WON! under the score");
                        break;
                    case PhaseKind.Transport:
                        if (game.Phase.T > 1.5f)
                        {
                            Capture(o, "12-transport", "the transport: the view fades to a warm white");
                        }
                        if (!game.MayMove && _moveStick != Vector2.Zero)
                        {
                            Fail("moving during the transport");
                        }
                        if (_script == Script.Fly && game.Phase.T < Game.TransportTime * 0.45f && input.PlaySpace.Altitude < 10f)
                        {
                            Fail("the transport's fade should happen where the player is, in the air");
                        }
                        break;
                    default:
                        if (game.Phase.T > 1f)
                        {
                            Capture(o, "13-temple-arrival", "arrived at the temple: the score top right with the temple's name as a second small line, YOU WON! under it (8 s)");
                            _templeStart = head;
                            if (_script == Script.Fly)
                            {
                                ArrivedOnTheGround(o, app);
                                Go(Stage.FlyTempleRecentre, time, "in the temple, on the ground");
                                break;
                            }
                            Go(Stage.TempleWalk, time, "in the temple");
                        }
                        break;
                }
                if (t > 20.0)
                {
                    Fail("no temple 20 s after winning");
                }
                break;
            case Stage.TempleWalk:
                if (_script == Script.Measure)
                {
                    // Outside: look round the meadow and at the temple, then walk to it.
                    Situation = "temple-outside";
                    if (t < 6.0)
                    {
                        _moveStick = Vector2.Zero;
                        _headYaw = 0.9f * MathF.Sin((float)t * 1.1f);
                        _headPitch = 0.15f + 0.15f * MathF.Sin((float)t * 0.7f);
                        if (t > 1.0)
                        {
                            Capture(o, "p-temple-outside", "measured situation 'temple-outside': the temple from the arrival point");
                        }
                    }
                    else
                    {
                        _headYaw = 0f;
                        _headPitch = 0f;
                        _moveStick = t < 14.0 ? new Vector2(0f, 1f) : Vector2.Zero;
                    }
                    if (t > 14.5)
                    {
                        if (TempleInterior(game.DestinedTemple) is not (Vector3 at, Vector3 target))
                        {
                            Fail("the temple's interior camera could not be read");
                            return o;
                        }
                        _teleport = (at, HeadingBetween(at, target));
                        _headYaw = 0f;
                        Go(Stage.TempleInside, time, "walked to the temple; now inside");
                    }
                    return o;
                }
                _moveStick = t < 4.0 ? new Vector2(0f, 1f) : Vector2.Zero;
                if (t > 4.5)
                {
                    float walked = _templeStart is Vector3 s ? Vector3.Distance(s, head) : 0f;
                    if (walked < 4f)
                    {
                        Fail(string.Create(CultureInfo.InvariantCulture, $"walked only {walked:0.0} m in the temple"));
                    }
                    Capture(o, "14-temple-walk", "after walking 4 s towards the temple: closer to it; the score and the temple's name small top right");
                    Go(Stage.HoldRing, time, "walked in the temple");
                }
                break;
            case Stage.TempleInside:
                Situation = "temple-inside";
                _moveStick = Vector2.Zero;
                // Look round inside (a full turn in 10 s), then up at the roof.
                if (t < 10.0)
                {
                    _headYaw = Glam.WrapAngle((float)(t / 10.0 * Math.Tau));
                    _headPitch = 0.1f;
                }
                else
                {
                    _headYaw = 0f;
                    _headPitch = MathF.Min((float)(t - 10.0) * 0.4f, 0.9f);
                }
                if (t > 0.5)
                {
                    Capture(o, "p-temple-inside", "measured situation 'temple-inside': from the temple's suggested interior camera towards its target");
                }
                if (t > 13.0)
                {
                    o.Add(new ScriptStep(StepKind.Finish, null));
                }
                break;
            case Stage.HoldRing:
            case Stage.CancelHold:
                // Hold the menu button; in the menu script let go at half the ring first.
                _menuHeld = true;
                _moveStick = Vector2.Zero;
                if (MenuHold(input) >= 0.5f)
                {
                    Capture(o, _stage == Stage.HoldRing ? "15-hold-ring" : "m01-hold-ring", "the MENU button held: a large yellow ring filling clockwise with KEEP HOLDING in the middle, straight ahead");
                    if (_stage == Stage.CancelHold)
                    {
                        _menuHeld = false;
                        Go(Stage.OpenMenu, time, "released at half the ring");
                    }
                }
                if (game.Paused)
                {
                    _menuHeld = false;
                    if (_script == Script.Fly && _stage == Stage.HoldRing)
                    {
                        if (input.PlaySpace.Altitude < 4f)
                        {
                            Fail("the menu should open in the air");
                        }
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"the menu opened {input.PlaySpace.Altitude:0.0} m up"));
                    }
                    Capture(o, _stage == Stage.HoldRing ? "16-menu-open" : "m02-menu-open", "the ring completed: the game menu with RESUME (highlighted), REALIGN, RECENTRE, RESTART, QUIT");
                    Go(Stage.MenuChooseRestart, time, "menu open");
                }
                if (t > 5.0)
                {
                    Fail("the menu did not open after a long hold");
                }
                break;
            case Stage.OpenMenu:
                // Cancelled: the ring must be gone and the menu closed; then hold again.
                if (t < 0.5)
                {
                    if (game.Paused)
                    {
                        Fail("a released half hold opened the menu");
                    }
                    if (t > 0.3 && MenuHold(input) >= 0f)
                    {
                        Fail("the ring stayed after letting go");
                    }
                    if (t > 0.35)
                    {
                        Capture(o, "m01b-ring-cancelled", "let go early: the ring is gone, no menu");
                    }
                }
                else
                {
                    _menuHeld = true;
                    if (game.Paused)
                    {
                        _menuHeld = false;
                        Capture(o, "m02-menu-open", "the ring completed: the game menu with RESUME (highlighted), REALIGN, RECENTRE, RESTART, QUIT");
                        _frozen = game.Animals.Select(a => a.Position).Append(game.Avian.Position).ToList();
                        Go(Stage.PausedCheck, time, "menu open");
                    }
                    if (t > 4.0)
                    {
                        Fail("the menu did not open");
                    }
                }
                break;
            case Stage.PausedCheck:
            {
                _moveStick = Vector2.Zero;
                List<Vector3> now = game.Animals.Select(a => a.Position).Append(game.Avian.Position).ToList();
                if (_frozen == null || !_frozen.SequenceEqual(now))
                {
                    Fail("the world moved while the menu was open");
                }
                if (t > 2.0)
                {
                    Go(Stage.TapClose, time, "paused for 2 s");
                }
                break;
            }
            case Stage.TapClose:
                _menuHeld = t < 0.25;
                if (!game.Paused)
                {
                    Capture(o, "m03-closed-by-tap", "a short tap of MENU closed the menu; the game goes on");
                    _recentresBefore = app.Recentred;
                    Go(Stage.MenuRecentre, time, "closed by a tap");
                }
                if (t > 2.0)
                {
                    Fail("a tap did not close the menu");
                }
                break;
            case Stage.MenuRecentre:
                // Open the menu, one push down to RECENTRE, pull the trigger.
                _menuHeld = t > 0.3 && !game.Paused && _triggers == 0f;
                if (game.Paused)
                {
                    // (Pushed and released on alternate frames: one step per push, past REALIGN.)
                    bool above = game.MenuSelected is MenuItem.Resume or MenuItem.Realign;
                    _menuStick = above && t > 2.5 && _menuStick == 0f ? -1f : 0f;
                    if (game.MenuSelected == MenuItem.Recentre)
                    {
                        Capture(o, "m03b-menu-recentre", "the menu with RECENTRE highlighted (recentring with one controller)");
                        _triggers = 1f;
                    }
                }
                if (_triggers > 0f && !game.Paused && app.Recentred > _recentresBefore)
                {
                    _triggers = 0f;
                    _menuStick = 0f;
                    Go(Stage.OpenForRestart, time, "recentred from the menu");
                }
                if (t > 6.0)
                {
                    Fail($"RECENTRE from the menu did not happen (menu {(game.Paused ? "open at " + game.MenuSelected : "closed")})");
                }
                break;
            case Stage.VolumeAndChord:
                // Two volume-up presses, then both Windows buttons briefly together.
                if (Math.Abs(t - 0.2) < 0.006 || Math.Abs(t - 0.5) < 0.006)
                {
                    _volumePress = 1;
                }
                if (t > 0.8)
                {
                    if (app.Volume != GameSettings.DefaultVolume + 2)
                    {
                        Fail($"volume {app.Volume} after two presses up");
                    }
                    Capture(o, "m00-volume", "two presses of the headset's volume-up button: a small VOLUME 7 indicator with seven of ten bars lit, under the score top right");
                }
                _windows = t >= 1.0 && t < 1.25;
                if (t > 1.6)
                {
                    if (app.Recentred != 1)
                    {
                        Fail($"both Windows buttons did not recentre ({app.Recentred} recentres)");
                    }
                    Go(Stage.CancelHold, time, "volume and recentre done");
                }
                break;
            case Stage.OpenForRestart:
                // (A press within 0.15 s of the last release would continue that press.)
                _menuHeld = t > 0.5;
                if (game.Paused)
                {
                    _menuHeld = false;
                    Go(Stage.MenuChooseRestart, time, "menu open again");
                }
                if (t > 4.5)
                {
                    Fail("the menu did not open");
                }
                break;
            case Stage.MenuChooseRestart:
                _menuHeld = false;
                _restartSeed ??= game.Forest.Seed;
                // Three pushes down: REALIGN, RECENTRE, then RESTART.
                _menuStick = (t >= 0.4 && t < 0.6) || (t >= 0.8 && t < 1.0) || (t >= 1.2 && t < 1.4) ? -1f : 0f;
                if (t > 1.4 && game.Paused && game.MenuSelected == MenuItem.Restart)
                {
                    Capture(o, _script == Script.Playthrough ? "17-menu-restart" : "m04-menu-restart", "left stick pushed down three times: RESTART highlighted in yellow (five entries: RESUME, REALIGN, RECENTRE, RESTART, QUIT)");
                    _triggers = t > 1.8 ? 1f : 0f;
                }
                if (_triggers > 0f && !game.Paused)
                {
                    _triggers = 0f;
                    if (game.Score != 0 || game.Phase.Kind != PhaseKind.Forest || game.Forest.Seed == _restartSeed)
                    {
                        Fail("RESTART did not start a new forest at score 0");
                    }
                    Go(Stage.AfterRestart, time, "restarted");
                }
                if (t > 4.0)
                {
                    Fail($"RESTART not reached (menu {(game.Paused ? "open at " + game.MenuSelected : "closed")})");
                }
                break;
            case Stage.AfterRestart:
                _headY = 0f;
                if (t > 1.0)
                {
                    Capture(o, _script == Script.Playthrough ? "18-restarted-from-temple" : _script == Script.Fly ? "f12-restarted-on-the-ground" : "m05-restarted-in-forest", "after RESTART: a new forest, score 0, at the start clearing");
                    if (_script == Script.Fly && (input.PlaySpace.Altitude != 0f || game.Flight.Altitude != 0f))
                    {
                        Fail(string.Create(CultureInfo.InvariantCulture, $"RESTART in the air did not put the player on the ground (altitude {input.PlaySpace.Altitude:0.00} m)"));
                    }
                    else if (_script == Script.Fly)
                    {
                        Passed(time, "RESTART from the air: a new forest, the player on the ground at the start");
                    }
                    if (MathF.Abs(head.X) > 1f || MathF.Abs(head.Z) > 1f)
                    {
                        Fail($"not back at the start: {head}");
                    }
                    Go(Stage.MenuOpenForQuit, time, "open the menu to quit");
                }
                break;
            case Stage.MenuOpenForQuit:
                _menuHeld = true;
                if (game.Paused)
                {
                    _menuHeld = false;
                    Go(Stage.PointQuit, time, "menu open");
                }
                if (t > 4.0)
                {
                    Fail("the menu did not open");
                }
                break;
            case Stage.PointQuit:
                // Point the right controller at the QUIT entry, then pull the trigger.
                if (_menuOpenedAt is (Vector3 at0, float gaze))
                {
                    _pointAt = at0 + PlaySpace.HeadingForward(gaze) * 2f + Vector3.UnitY * (0.52f - 0.42f * 4);
                }
                if (game.Paused && game.MenuSelected == MenuItem.Quit)
                {
                    Capture(o, _script == Script.Playthrough ? "19-menu-quit-pointed" : "m06-menu-quit-pointed", "the right controller's ray points at QUIT: QUIT highlighted");
                    _triggers = 1f;
                }
                if (t > 4.0)
                {
                    Fail($"could not point at QUIT (menu {(game.Paused ? "open at " + game.MenuSelected : "closed")})");
                }
                break;
        }
        if (_script == Script.Fly)
        {
            AfterFly(o, time, app);
        }
        return o;
    }
}
