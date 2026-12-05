using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using ForestGame.App;
using ForestGame.Rules.Sim;

namespace ForestGame.Headless;

/// <summary>The flying script (<see cref="Script.Fly"/>) of the scripted player.</summary>
public sealed partial class ScriptedPlayer
{
    private bool _leftGrip;
    private bool _rightGrip;
    private Tree? _flyTree;
    private int _flyStep;
    private float? _lastAltitude;
    private float _lastSpeed;
    private float _dropVignette;
    private float _restAltitude;
    private Vector3 _flyFrom;
    private int _dropsBefore;
    private ulong _lastFrame;
    private bool _teleportShown;

    /// <summary>The highest altitude the frames showed, metres.</summary>
    public float HighestAltitude { get; private set; }

    /// <summary>The altitude the Avian took the animal at, metres (null: not yet).</summary>
    public float? HandOverAltitude { get; private set; }

    /// <summary>The checks of the flying script that passed, one line each.</summary>
    public List<string> FlightChecks { get; } = new List<string>();

    private void Passed(double time, string what)
    {
        FlightChecks.Add(what);
        Log.Add(string.Create(CultureInfo.InvariantCulture, $"[{time,7:0.00} s] OK: {what}"));
    }

    /// <summary>
    /// A lone tree of moderate height near the start, for landing on and walking into: below the ceiling, nothing
    /// else within 6 m of its trunk, inside the forest.
    /// </summary>
    private static Tree? LoneTree(Game game)
    {
        Forest forest = game.Forest;
        float ceiling = game.Options.Rules.Ceiling;
        foreach (Tree t in forest.Trees.OrderBy(t => t.Position.Length()))
        {
            var c = new Vector2(t.Position.X, t.Position.Z);
            if (t.Height < 12f || t.Height > ceiling - 6f || MathF.Abs(c.X) > 45f || MathF.Abs(c.Y) > 45f)
            {
                continue;
            }
            bool alone = forest.Colliders.All(k => k.Center == c || Vector2.Distance(k.Center, c) > 6f + k.Radius);
            if (alone)
            {
                return t;
            }
        }
        return null;
    }

    /// <summary>Every frame of the flying script: what must always hold.</summary>
    private void AfterFly(List<ScriptStep> o, double time, ForestApp app)
    {
        Game game = app.Game;
        FrameInput input = app.Input;
        void Fail(string why) => o.Add(new ScriptStep(StepKind.Fail, why));
        float altitude = input.PlaySpace.Altitude;
        HighestAltitude = MathF.Max(HighestAltitude, altitude);
        GameRules rules = game.Options.Rules;
        if (altitude < 0f || altitude > rules.Ceiling + 1e-3f)
        {
            Fail(string.Create(CultureInfo.InvariantCulture, $"altitude {altitude:0.000} m is outside the ground and the ceiling"));
        }
        // Never inside an obstacle below its top (one the player could not walk into on the ground).
        Vector3 head = input.Head.Position;
        var at = new Vector2(head.X, head.Z);
        if (game.Phase.Kind == PhaseKind.Forest)
        {
            foreach (Collider c in game.Forest.Colliders)
            {
                if (c.Top > altitude + 1e-3f && Vector2.Distance(c.Center, at) < c.Radius + WorldConstants.PlayerRadius - 0.03f)
                {
                    Fail(string.Create(CultureInfo.InvariantCulture, $"inside an obstacle (top {c.Top:0.0} m) at an altitude of {altitude:0.00} m"));
                    break;
                }
            }
        }
        // Smooth: the vertical speed never jumps (teleports to the ground apart).
        // (A teleport of the game - the temple's arrival, a restart - puts the player on the ground in the frame after
        //  its update: that frame's jump is not a jolt.)
        bool teleported = _teleportShown || input.Frame != _lastFrame + 1;
        _teleportShown = app.LastEvents.Any(e => e is GameEvent.Teleport);
        _lastFrame = input.Frame;
        if (_lastAltitude is float last && !teleported && input.Dt > 0f)
        {
            float speed = (altitude - last) / input.Dt;
            float accel = MathF.Max(rules.DropSpeed / Flight.DropEaseSeconds, MathF.Max(rules.RiseSpeed, rules.DescendSpeed) / Flight.EaseSeconds);
            if (MathF.Abs(speed - _lastSpeed) > accel * input.Dt + 0.7f)
            {
                Fail(string.Create(CultureInfo.InvariantCulture, $"a jolt: the vertical speed went from {_lastSpeed:0.00} to {speed:0.00} m/s in one frame"));
            }
            if (speed > rules.RiseSpeed + 0.01f || speed < -rules.DropSpeed - 0.01f)
            {
                Fail(string.Create(CultureInfo.InvariantCulture, $"a vertical speed of {speed:0.00} m/s"));
            }
            _lastSpeed = speed;
        }
        else
        {
            _lastSpeed = 0f;
        }
        _lastAltitude = altitude;
        _dropVignette = MathF.Max(_dropVignette, app.FlightVignette);
        double t = time - _since;
        Tree tree = _flyTree ?? default;
        var trunk = new Vector2(tree.Position.X, tree.Position.Z);
        switch (_stage)
        {
            case Stage.FlyRise:
                // The left grip button held: up to the ceiling, looking out a little below the horizon.
                _flyTree ??= LoneTree(game);
                if (_flyTree == null)
                {
                    Fail("no lone tree to land on near the start");
                    return;
                }
                _leftGrip = true;
                _moveStick = Vector2.Zero;
                _headPitch = -0.25f;
                if (altitude > 8f)
                {
                    Capture(o, "f01-rising", "rising with the left grip button: about 8 m up among the trunks, the controllers along");
                }
                if (game.Flight.Altitude >= rules.Ceiling && altitude >= rules.Ceiling - 1e-3f)
                {
                    _leftGrip = false;
                    if (t > 0.5 && game.Flight.State == FlightState.Hovering)
                    {
                        Capture(o, "f02-from-the-ceiling", "at the ceiling, 40 m up: over the treetops, the forest fading into the fog");
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"rose to the ceiling ({altitude:0.00} m) and stopped there; {game.Blocking.Count} of {game.Blocking.Total} obstacles still block up here"));
                        _flyFrom = head;
                        Go(Stage.FlyWalkHigh, time, "at the ceiling");
                    }
                }
                if (t > 40.0)
                {
                    Fail("did not reach the ceiling in 40 s");
                }
                break;
            case Stage.FlyWalkHigh:
                // Walking up there: over the trees, nothing below the feet blocks.
                _moveStick = t < 3.0 ? new Vector2(0f, 1f) : Vector2.Zero;
                _headPitch = -0.35f;
                if (t > 3.3)
                {
                    float walked = Vector2.Distance(new Vector2(_flyFrom.X, _flyFrom.Z), at);
                    if (walked < 3.5f || MathF.Abs(altitude - rules.Ceiling) > 1e-3f)
                    {
                        Fail(string.Create(CultureInfo.InvariantCulture, $"walked {walked:0.0} m at the ceiling (altitude {altitude:0.00} m)"));
                    }
                    Passed(time, string.Create(CultureInfo.InvariantCulture, $"walked {walked:0.0} m at the ceiling, the altitude kept"));
                    _headYaw = 0f;
                    _teleport = (tree.Position, 0f);
                    Go(Stage.FlyOntoTree, time, string.Create(CultureInfo.InvariantCulture, $"over a {tree.Height:0.0} m tree"));
                }
                break;
            case Stage.FlyOntoTree:
                // The right grip button held over the trunk: down onto the treetop, resting there.
                _moveStick = Vector2.Zero;
                _rightGrip = t > 0.2;
                _headPitch = -0.5f;
                if (t > 0.2 && Vector2.Distance(at, trunk) < 0.1f && altitude < tree.Height - 1e-3f)
                {
                    Fail(string.Create(CultureInfo.InvariantCulture, $"went below the treetop ({altitude:0.00} m, the top {tree.Height:0.00} m)"));
                }
                if (game.Flight.State == FlightState.Resting && MathF.Abs(altitude - tree.Height) < 1e-3f)
                {
                    if (t > 1.0 + (rules.Ceiling - tree.Height) / rules.DescendSpeed)
                    {
                        Capture(o, "f03-on-a-treetop", "resting on a treetop (the right grip button still held): the crown underfoot, the forest around");
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"came down onto the treetop and rests there with the right grip button held ({altitude:0.00} m, the tree {tree.Height:0.00} m)"));
                        _rightGrip = false;
                        _restAltitude = altitude;
                        _flyFrom = head;
                        Go(Stage.FlyWalkClear, time, "resting on the treetop");
                    }
                }
                if (t > 40.0)
                {
                    Fail($"did not come to rest on the treetop (flight {game.Flight.State}, altitude {altitude:0.00} m)");
                }
                break;
            case Stage.FlyWalkClear:
                // Walk off the top: the player stays at that height (not falling), then comes down with the right
                // grip button to what is below.
                _headPitch = -0.3f;
                _moveStick = t < 1.5 ? new Vector2(0f, 1f) : Vector2.Zero;
                if (t > 1.6 && t < 2.0)
                {
                    if (Vector2.Distance(at, trunk) < tree.TrunkRadius + WorldConstants.PlayerRadius || MathF.Abs(altitude - _restAltitude) > 1e-3f)
                    {
                        Fail(string.Create(CultureInfo.InvariantCulture, $"walking clear of the top: {Vector2.Distance(at, trunk):0.00} m from the trunk at {altitude:0.00} m"));
                    }
                    else if (_flyStep == 0)
                    {
                        _flyStep = 1;
                        Passed(time, "walked clear of the treetop and stayed at its height (not falling)");
                    }
                }
                _rightGrip = t > 2.0;
                if (t > 2.5 && (game.Flight.State is FlightState.Grounded or FlightState.Resting) && MathF.Abs(altitude - game.Flight.Support) < 1e-3f)
                {
                    Capture(o, "f04-down-after-walking-clear", "came down after walking clear of the treetop (the right grip button)");
                    Passed(time, string.Create(CultureInfo.InvariantCulture, $"came down to what is below ({altitude:0.00} m)"));
                    _rightGrip = false;
                    _flyStep = 0;
                    Go(Stage.FlyDropOntoTree, time, "down again");
                }
                if (t > 40.0)
                {
                    Fail("did not come down after walking clear");
                }
                break;
            case Stage.FlyDropOntoTree:
                // Up above the tree again, over its trunk, both grip buttons: a fast drop onto its top.
                _moveStick = Vector2.Zero;
                _headPitch = -0.4f;
                if (_flyStep == 0)
                {
                    _leftGrip = true;
                    if (altitude >= tree.Height + 4f)
                    {
                        _leftGrip = false;
                        _headYaw = 0f;
                        _teleport = (tree.Position, 0f);
                        _flyStep = 1;
                        _dropsBefore = game.Flight.Drops;
                        _dropVignette = 0f;
                        _since = time;
                    }
                }
                else if (_flyStep == 1)
                {
                    bool both = t > 0.3 && t < 0.45;
                    _leftGrip = both;
                    _rightGrip = both;
                    if (t > 0.5 && game.Flight.State == FlightState.Resting && MathF.Abs(altitude - tree.Height) < 1e-3f)
                    {
                        if (game.Flight.Drops != _dropsBefore + 1 || _dropVignette < 0.5f)
                        {
                            Fail(string.Create(CultureInfo.InvariantCulture, $"the drop: {game.Flight.Drops - _dropsBefore} drop(s), vignette at most {_dropVignette:0.00}"));
                        }
                        Capture(o, "f05-dropped-onto-a-treetop", "after a drop with both grip buttons: standing on the treetop");
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"dropped with both grip buttons onto the treetop ({altitude:0.00} m; the comfort vignette up to {_dropVignette:0.00} during the drop)"));
                        _flyStep = 0;
                        Go(Stage.FlyDropToGround, time, "on the treetop after a drop");
                    }
                }
                if (t > 40.0)
                {
                    Fail($"the drop onto the treetop did not happen (flight {game.Flight.State}, altitude {altitude:0.00} m)");
                }
                break;
            case Stage.FlyDropToGround:
                // Walk clear, then both grip buttons: a drop to the ground.
                _headPitch = -0.3f;
                _moveStick = t < 1.5 ? new Vector2(0f, 1f) : Vector2.Zero;
                bool drop = t > 1.7 && t < 1.85;
                _leftGrip = drop;
                _rightGrip = drop;
                if (t > 2.0 && game.Flight.State is FlightState.Grounded or FlightState.Resting && MathF.Abs(altitude - game.Flight.Support) < 1e-3f)
                {
                    if (game.Flight.State == FlightState.Resting)
                    {
                        Fail("the drop to the ground stopped on another top: choose a lone tree");
                    }
                    Capture(o, "f06-dropped-to-the-ground", "after a drop with both grip buttons: on the ground beside the tree");
                    Passed(time, "walked clear and dropped with both grip buttons to the ground");
                    // Next: 2.5 m east of the trunk, facing west, on the ground.
                    _headYaw = 0f;
                    _teleport = (tree.Position + new Vector3(2.5f, 0f, 0f), MathF.PI / 2f);
                    _flyStep = 0;
                    Go(Stage.FlyBlocked, time, "on the ground");
                }
                if (t > 20.0)
                {
                    Fail("the drop to the ground did not happen");
                }
                break;
            case Stage.FlyBlocked:
                // Below the top the trunk blocks; above it the player walks over it.
                _headPitch = 0f;
                if (_flyStep == 0)
                {
                    _moveStick = t > 0.2 && t < 2.7 ? new Vector2(0f, 1f) : Vector2.Zero;
                    if (t > 2.8)
                    {
                        float gap = Vector2.Distance(at, trunk);
                        if (head.X < tree.Position.X || gap < tree.TrunkRadius + WorldConstants.PlayerRadius - 0.03f)
                        {
                            Fail(string.Create(CultureInfo.InvariantCulture, $"walked into the tree on the ground ({gap:0.00} m from its trunk)"));
                        }
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"on the ground the trunk blocks ({gap:0.00} m from its centre)"));
                        _flyStep = 1;
                    }
                }
                else if (_flyStep == 1)
                {
                    _moveStick = Vector2.Zero;
                    _leftGrip = altitude < tree.Height + Blocking.Release + 0.3f;
                    if (!_leftGrip && game.Flight.State == FlightState.Hovering)
                    {
                        _flyStep = 2;
                        _since = time;
                    }
                }
                else if (_flyStep == 2)
                {
                    _moveStick = t < 3.0 ? new Vector2(0f, 1f) : Vector2.Zero;
                    _headPitch = -0.6f;
                    if (t > 1.6)
                    {
                        Capture(o, "f07-over-the-tree", "above the treetop the tree does not block: walking over it, the crown below");
                    }
                    if (t > 3.2)
                    {
                        if (head.X > tree.Position.X - tree.TrunkRadius - WorldConstants.PlayerRadius)
                        {
                            Fail("above the treetop the tree still blocked");
                        }
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"above the top ({altitude:0.0} m) the player walked over the tree"));
                        _flyStep = 3;
                    }
                }
                else
                {
                    _moveStick = Vector2.Zero;
                    _rightGrip = true;
                    if (game.Flight.State == FlightState.Grounded && altitude == 0f)
                    {
                        _rightGrip = false;
                        _flyStep = 0;
                        _headYaw = 0f;
                        _headPitch = 0f;
                        Go(Stage.FlyHoverOverAnimal, time, "back on the ground");
                    }
                    else if (game.Flight.State == FlightState.Resting)
                    {
                        _moveStick = new Vector2(0f, 1f);
                    }
                }
                if (t > 60.0)
                {
                    Fail("the blocking check did not finish");
                }
                break;
            case Stage.FlyHoverOverAnimal:
            {
                // Hovering a little above an animal (beyond the ground tolerance), leaning down with both triggers: no
                // pick-up.
                Animal animal = game.Animals.Where(a => a.Present && a.Activity.Kind != ActivityKind.Held).OrderBy(a => Vector3.Distance(a.Position, head)).FirstOrDefault();
                if (animal == null)
                {
                    Fail("no animals");
                    return;
                }
                if (_flyStep == 0)
                {
                    // Beside it (on a side where nothing blocks), facing it.
                    _target = animal.Id;
                    _headYaw = 0f;
                    foreach (Vector3 side in new[] { new Vector3(0f, 0f, 0.7f), new Vector3(0f, 0f, -0.7f), new Vector3(0.7f, 0f, 0f), new Vector3(-0.7f, 0f, 0f) })
                    {
                        Vector3 spot = animal.Position + side;
                        if (!game.Forest.Blocked(new Vector2(spot.X, spot.Z), WorldConstants.PlayerRadius + 0.05f))
                        {
                            _teleport = (spot, HeadingBetween(spot, animal.Position));
                            break;
                        }
                    }
                    _flyStep = 1;
                    _since = time;
                }
                else if (_flyStep == 1)
                {
                    _leftGrip = altitude < rules.GroundTolerance + 0.4f && t > 0.2;
                    if (!_leftGrip && t > 0.5)
                    {
                        _flyStep = 2;
                        _since = time;
                    }
                }
                else if (_flyStep == 2)
                {
                    _headY = MathF.Max(_headY - 0.6f * Dt, -0.42f);
                    _headPitch = MathF.Max(_headPitch - 1.2f * Dt, -0.65f);
                    _triggers = t > 0.8 ? 1f : 0f;
                    if (game.Held != null || game.Candidate != null)
                    {
                        Fail(string.Create(CultureInfo.InvariantCulture, $"an animal could be picked up {altitude:0.00} m above the ground"));
                    }
                    if (t > 1.5)
                    {
                        if (game.AnimalBelow == null)
                        {
                            Fail("hovering over an animal: the game does not say to land");
                        }
                        Capture(o, "f08-hovering-over-an-animal", "leaning down with both triggers half a metre above an animal: no pick-up; message LAND TO PICK UP top right");
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"no pick-up {altitude:0.00} m above the ground, leaning down with both triggers"));
                        _triggers = 0f;
                        _flyStep = 3;
                    }
                }
                else
                {
                    _rightGrip = true;
                    _headY = MathF.Min(_headY + 0.6f * Dt, 0f);
                    if (game.Flight.State == FlightState.Grounded && altitude == 0f)
                    {
                        _rightGrip = false;
                        _flyStep = 0;
                        Go(Stage.Seek, time, "on the ground again: pick it up there");
                    }
                }
                if (t > 30.0)
                {
                    Fail("the hovering check did not finish");
                }
                break;
            }
            case Stage.FlyTempleRecentre:
                // At the temple, on the ground: up 5 m, then both Windows buttons recentre - the altitude is kept.
                _moveStick = Vector2.Zero;
                _headPitch = 0f;
                if (_flyStep == 0)
                {
                    _leftGrip = altitude < 5f;
                    if (!_leftGrip && game.Flight.State == FlightState.Hovering)
                    {
                        _flyStep = 1;
                        _since = time;
                        _restAltitude = altitude;
                        _recentresBefore = app.Recentred;
                    }
                }
                else
                {
                    _windows = t > 0.2 && t < 0.45;
                    if (t > 0.8)
                    {
                        _windows = false;
                        if (app.Recentred != _recentresBefore + 1 || MathF.Abs(altitude - _restAltitude) > 1e-3f)
                        {
                            Fail(string.Create(CultureInfo.InvariantCulture, $"a recentre in the air: {app.Recentred - _recentresBefore} recentre(s), altitude {_restAltitude:0.00} -> {altitude:0.00} m"));
                        }
                        Capture(o, "f10-recentred-in-the-air", "recentred with both Windows buttons 5 m up at the temple: still 5 m up");
                        Passed(time, string.Create(CultureInfo.InvariantCulture, $"a recentre in the air kept the altitude ({altitude:0.00} m)"));
                        _flyStep = 0;
                        Go(Stage.HoldRing, time, "the menu, in the air");
                    }
                }
                if (t > 20.0)
                {
                    Fail("the recentre in the air did not happen");
                }
                break;
        }
    }

    /// <summary>The fly script's carrying: up to 15 m with the animal while She comes, then the usual hand-over.</summary>
    private void CarryUp(List<ScriptStep> o, ForestApp app, double time)
    {
        FrameInput input = app.Input;
        float altitude = input.PlaySpace.Altitude;
        _leftGrip = altitude < 15f;
        Game game = app.Game;
        if (game.Avian.State.Kind == AvianStateKind.Hovering && altitude >= 14f)
        {
            float eyes = input.Head.Position.Y - Avian.HoverBelowEyes;
            if (MathF.Abs(game.Avian.Position.Y - eyes) > 0.5f)
            {
                o.Add(new ScriptStep(StepKind.Fail, string.Create(CultureInfo.InvariantCulture, $"the Avian hovers at {game.Avian.Position.Y:0.0} m, the player's eyes are at {input.Head.Position.Y:0.0} m")));
            }
            Capture(o, "f09-avian-in-the-air", "15 m up holding the animal: the Avian hovers in front at eye level, ready to receive");
            if (!FlightChecks.Contains("the Avian came in front of the player at eye level in the air"))
            {
                Passed(time, "the Avian came in front of the player at eye level in the air");
            }
        }
    }

    private void HandedOverInTheAir(List<ScriptStep> o, ForestApp app)
    {
        HandOverAltitude = app.Input.PlaySpace.Altitude;
        if (HandOverAltitude < 10f)
        {
            o.Add(new ScriptStep(StepKind.Fail, "the hand-over was not in the air"));
        }
    }

    private void ArrivedOnTheGround(List<ScriptStep> o, ForestApp app)
    {
        FrameInput input = app.Input;
        if (input.PlaySpace.Altitude != 0f || app.Game.Flight.Altitude != 0f)
        {
            o.Add(new ScriptStep(StepKind.Fail, string.Create(CultureInfo.InvariantCulture, $"arrived at the temple {input.PlaySpace.Altitude:0.00} m up")));
            return;
        }
        if (HandOverAltitude == null)
        {
            o.Add(new ScriptStep(StepKind.Fail, "won without the hand-over in the air"));
            return;
        }
        Passed(app.GameTime, string.Create(CultureInfo.InvariantCulture, $"won in the air ({HandOverAltitude:0.0} m) and arrived at the temple on the ground"));
    }
}
