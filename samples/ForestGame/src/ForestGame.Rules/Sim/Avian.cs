using System;
using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Sim;

/// <summary>What the Avian is doing.</summary>
public enum AvianStateKind
{
    /// <summary>Flying patterns in the sky.</summary>
    Roaming,
    /// <summary>Coming down to the player.</summary>
    Descending,
    /// <summary>Hovering in front of the player, ready to receive.</summary>
    Hovering,
    /// <summary>Carrying an animal out of sight.</summary>
    CarryingAway,
    /// <summary>Out of sight, depositing the animal.</summary>
    Away,
    /// <summary>Coming back to the roaming pattern.</summary>
    Returning,
}

/// <summary>What the Avian is doing, with the state's own values.</summary>
/// <param name="Kind">The state.</param>
/// <param name="From">Descending, CarryingAway, Returning: where it began.</param>
/// <param name="T">Seconds into the state (all but Roaming and Hovering).</param>
/// <param name="Duration">Descending: its duration.</param>
public readonly record struct AvianState(AvianStateKind Kind, Vector3 From, float T, float Duration)
{
    /// <summary>A short name.</summary>
    public string Name => Kind switch
    {
        AvianStateKind.Roaming => "roaming",
        AvianStateKind.Descending => "descending",
        AvianStateKind.Hovering => "hovering",
        AvianStateKind.CarryingAway => "carrying away",
        AvianStateKind.Away => "away",
        _ => "returning",
    };
}

/// <summary>A kind of roaming pattern.</summary>
public enum PatternKind
{
    /// <summary>A circle: A = radius (metres), Rate = turns per second (sign: direction).</summary>
    Circle,
    /// <summary>A figure eight: A = size (metres), Rate = cycles per second.</summary>
    FigureEight,
    /// <summary>An ellipse whose height swoops up and down: A = long radius, B = short radius, Rate = cycles per second.</summary>
    Swoop,
    /// <summary>A lazy meander: A = size (metres), Rate = cycles per second.</summary>
    Meander,
}

/// <summary>A roaming pattern.</summary>
/// <param name="Kind">Which pattern.</param>
/// <param name="A">Its size or long radius, metres.</param>
/// <param name="B">Its short radius (Swoop), metres.</param>
/// <param name="Rate">Cycles per second.</param>
public readonly record struct Pattern(PatternKind Kind, float A, float B, float Rate);

/// <summary>What happened to the Avian in a step, for sounds and prompts.</summary>
public enum AvianEvent
{
    /// <summary>She started coming down.</summary>
    Descending,
    /// <summary>She arrived in front of the player.</summary>
    Arrived,
    /// <summary>She is out of sight with the animal.</summary>
    OutOfSight,
    /// <summary>She is back in Her roaming flight.</summary>
    Back,
}

/// <summary>
/// The Avian: a winged humanoid always in the sky, flying varying patterns and flapping Her
/// wings. When the player picks up an animal She descends and hovers in front of them to receive
/// it; She carries it out of sight to deposit it somewhere unseen, comes back and resumes Her
/// flight.
/// </summary>
/// <remarks>
/// Roaming: patterns 10 to 22 m up around a centre that follows the player lazily, each for 12
/// to 20 s, wings 1.1 beats per second, now and then a glide. Descending: a curve down to the
/// hover point, 2.5 to 6 s. Hovering: 1.6 m in front of the player, turning slowly (25 degrees
/// per second) to stay in front of where they look. CarryingAway: out to 95 m away and 45 m up
/// in 6 s. Away: 2.5 s. Returning: back to the roaming pattern in 6 s (or straight down to the
/// player again if they hold another animal meanwhile).
/// </remarks>
public sealed class Avian
{
    /// <summary>Distance in front of the player She hovers at, metres (body centre).</summary>
    public const float HoverDistance = 1.6f;
    /// <summary>How far below the player's eyes Her body's centre hovers, metres.</summary>
    public const float HoverBelowEyes = 0.55f;
    /// <summary>Lowest roaming altitude, metres.</summary>
    public const float RoamAltitudeLow = 10f;
    /// <summary>Highest roaming altitude, metres.</summary>
    public const float RoamAltitudeHigh = 22f;
    /// <summary>How far She flies to be out of sight, metres from the player.</summary>
    public const float AwayDistance = 95f;
    /// <summary>Altitude when out of sight, metres.</summary>
    public const float AwayAltitude = 45f;
    /// <summary>Time to carry an animal out of sight, seconds.</summary>
    public const float CarryTime = 6f;
    /// <summary>Time spent out of sight depositing it, seconds.</summary>
    public const float AwayTime = 2.5f;
    /// <summary>Time to come back to the roaming pattern, seconds.</summary>
    public const float ReturnTime = 6f;
    /// <summary>Fastest roaming flight, metres per second.</summary>
    public const float RoamMaxSpeed = 9f;
    /// <summary>How fast the hover point turns to stay in front of the player, radians per second.</summary>
    public const float HoverTurnRate = 25f * MathF.PI / 180f;

    private Pattern _pattern;
    private float _patternTime;
    private float _patternLeft;
    private float _altitude;
    private Vector3 _centre;
    private float _hoverHeading;
    private float _glideLeft;
    private bool _wanted;
    private float _floor;
    private readonly Rng _rng;

    /// <summary>The Avian roaming above <paramref name="player"/> (world position), with Her own random stream.</summary>
    /// <param name="player">The player's head.</param>
    /// <param name="rng">Her random numbers.</param>
    public Avian(Vector3 player, Rng rng)
    {
        Position = player + new Vector3(0f, 16f, -20f);
        Velocity = Vector3.Zero;
        Heading = 0f;
        State = new AvianState(AvianStateKind.Roaming, default, 0f, 0f);
        WingPhase = 0f;
        FlapAmplitude = 1f;
        BeatRate = 1.1f;
        Carrying = null;
        _pattern = new Pattern(PatternKind.Circle, 18f, 0f, 0.03f);
        _patternTime = 0f;
        _patternLeft = 15f;
        _altitude = 16f;
        _centre = new Vector3(player.X, 0f, player.Z);
        _hoverHeading = 0f;
        _glideLeft = 0f;
        _wanted = false;
        _rng = rng;
        PickPattern();
        Position = RoamTarget();
    }

    /// <summary>Body centre, world.</summary>
    public Vector3 Position { get; private set; }

    /// <summary>Velocity, metres per second.</summary>
    public Vector3 Velocity { get; private set; }

    /// <summary>Which way She faces (heading, radians, positive left, 0 = north).</summary>
    public float Heading { get; private set; }

    /// <summary>What She does.</summary>
    public AvianState State { get; private set; }

    /// <summary>Wing-beat phase, 0 to 1 (0: wings up).</summary>
    public float WingPhase { get; private set; }

    /// <summary>How far the wings beat, 0 (gliding) to 1.</summary>
    public float FlapAmplitude { get; private set; }

    /// <summary>Wing beats per second now.</summary>
    public float BeatRate { get; private set; }

    /// <summary>The animal She carries (its id).</summary>
    public uint? Carrying { get; private set; }

    /// <summary>The pattern She flies while roaming.</summary>
    internal Pattern Pattern => _pattern;

    private static float Ease(float f)
    {
        f = Math.Clamp(f, 0f, 1f);
        return f * f * (3f - 2f * f);
    }

    /// <summary>A quadratic curve from a to b bulging through c.</summary>
    private static Vector3 Curve(Vector3 a, Vector3 c, Vector3 b, float f)
    {
        float u = 1f - f;
        return a * (u * u) + c * (2f * u * f) + b * (f * f);
    }

    private void PickPattern()
    {
        Rng r = _rng;
        float sign = r.Chance(0.5f) ? 1f : -1f;
        switch (r.Below(4))
        {
            case 0:
            {
                float radius = r.Range(12f, 26f);
                float rate = sign * r.Range(0.025f, 0.045f);
                _pattern = new Pattern(PatternKind.Circle, radius, 0f, rate);
                break;
            }
            case 1:
            {
                float size = r.Range(14f, 24f);
                float rate = r.Range(0.02f, 0.035f);
                _pattern = new Pattern(PatternKind.FigureEight, size, 0f, rate);
                break;
            }
            case 2:
            {
                float a = r.Range(16f, 28f);
                float b = r.Range(8f, 14f);
                float rate = sign * r.Range(0.025f, 0.04f);
                _pattern = new Pattern(PatternKind.Swoop, a, b, rate);
                break;
            }
            default:
            {
                float size = r.Range(12f, 22f);
                float rate = r.Range(0.02f, 0.03f);
                _pattern = new Pattern(PatternKind.Meander, size, 0f, rate);
                break;
            }
        }
        _patternLeft = r.Range(12f, 20f);
        _altitude = r.Range(RoamAltitudeLow + 2f, RoamAltitudeHigh - 3f);
    }

    /// <summary>Where the roaming pattern wants Her now.</summary>
    private Vector3 RoamTarget()
    {
        float t = _patternTime;
        const float tau = MathF.Tau;
        Vector3 offset;
        float dy;
        switch (_pattern.Kind)
        {
            case PatternKind.Circle:
            {
                float a = t * _pattern.Rate * tau;
                offset = new Vector3(MathF.Cos(a), 0f, MathF.Sin(a)) * _pattern.A;
                dy = 0f;
                break;
            }
            case PatternKind.FigureEight:
            {
                float a = t * _pattern.Rate * tau;
                float size = _pattern.A;
                offset = new Vector3(MathF.Sin(a) * size, 0f, MathF.Sin(2f * a) * size * 0.5f);
                dy = 1.5f * MathF.Cos(a * 2f);
                break;
            }
            case PatternKind.Swoop:
            {
                float p = t * _pattern.Rate * tau;
                offset = new Vector3(MathF.Cos(p) * _pattern.A, 0f, MathF.Sin(p) * _pattern.B);
                dy = 4f * MathF.Sin(p * 2f);
                break;
            }
            default:
            {
                float p = t * _pattern.Rate * tau;
                float size = _pattern.A;
                offset = new Vector3(MathF.Sin(p) * size, 0f, MathF.Sin(p * 0.7f + 1f) * size * 0.8f);
                dy = 2.5f * MathF.Sin(p * 1.3f);
                break;
            }
        }
        float y = Math.Clamp(_altitude + dy, RoamAltitudeLow, RoamAltitudeHigh);
        return _centre + offset + Vector3.UnitY * y;
    }

    /// <summary>
    /// Where She hovers for a player at <paramref name="head"/> (world): <see cref="HoverDistance"/>
    /// out along the hover heading (which <see cref="Update"/> turns slowly towards the player's gaze), at the
    /// player's eye level (Her body's centre <see cref="HoverBelowEyes"/> below the eyes, at least 0.9 m above the
    /// player's floor) - whatever the player's altitude.
    /// </summary>
    /// <param name="head">The player's head, world.</param>
    /// <returns>The hover point.</returns>
    public Vector3 HoverPoint(Vector3 head)
    {
        var d = new Vector3(-MathF.Sin(_hoverHeading), 0f, -MathF.Cos(_hoverHeading));
        return new Vector3(head.X, MathF.Max(head.Y - HoverBelowEyes, _floor + 0.9f), head.Z) + d * HoverDistance;
    }

    /// <summary>
    /// Asks Her to come and receive an animal (true), or tells Her it is no longer needed
    /// (false: the animal was set down).
    /// </summary>
    /// <param name="wanted">Whether She is wanted.</param>
    public void Want(bool wanted)
    {
        _wanted = wanted;
        if (!wanted && (State.Kind == AvianStateKind.Descending || State.Kind == AvianStateKind.Hovering))
        {
            State = new AvianState(AvianStateKind.Returning, Position, 0f, 0f);
        }
    }

    /// <summary>Whether She is hovering, ready to receive.</summary>
    public bool Ready => State.Kind == AvianStateKind.Hovering;

    /// <summary>She takes the animal <paramref name="id"/> and carries it away.</summary>
    /// <param name="id">The animal's id.</param>
    public void Take(uint id)
    {
        Carrying = id;
        _wanted = false;
        State = new AvianState(AvianStateKind.CarryingAway, Position, 0f, 0f);
    }

    /// <summary>Whether She can be seen (not out of sight depositing).</summary>
    public bool Visible => State.Kind != AvianStateKind.Away;

    /// <summary>
    /// Advances Her by <paramref name="dt"/> seconds for a player whose head is at
    /// <paramref name="head"/> looking towards <paramref name="gazeHeading"/> (radians), standing on a floor
    /// <paramref name="floor"/> metres above the ground (their altitude: while She hovers in front of them She rises
    /// and sinks with it at once, staying at their eye level).
    /// </summary>
    /// <param name="dt">Seconds.</param>
    /// <param name="head">The player's head, world.</param>
    /// <param name="gazeHeading">Where they look, radians.</param>
    /// <param name="floor">The player's altitude, metres (0 on the ground).</param>
    /// <returns>What happened, if anything.</returns>
    public AvianEvent? Update(float dt, Vector3 head, float gazeHeading, float floor = 0f)
    {
        AvianEvent? ev = null;
        if (State.Kind == AvianStateKind.Hovering && floor != _floor)
        {
            Position += Vector3.UnitY * (floor - _floor);
        }
        _floor = floor;
        // The roaming centre follows the player lazily (20 s time constant).
        var player = new Vector3(head.X, 0f, head.Z);
        _centre += (player - _centre) * (1f - MathF.Exp(-dt / 20f));
        _patternTime += dt;
        _patternLeft -= dt;
        if (_patternLeft <= 0f)
        {
            PickPattern();
            _patternTime = 0f;
        }
        // The hover direction turns slowly towards where the player looks.
        float turn = Glam.WrapAngle(gazeHeading - _hoverHeading);
        _hoverHeading = Glam.WrapAngle(_hoverHeading + Math.Clamp(turn, -HoverTurnRate * dt, HoverTurnRate * dt));
        Vector3 before = Position;
        Vector3 target;
        float follow;
        float beat;
        AvianState s = State;
        switch (s.Kind)
        {
            case AvianStateKind.Roaming:
                if (_wanted)
                {
                    float distance = Glam.Distance(Position, HoverPoint(head));
                    _hoverHeading = gazeHeading;
                    State = new AvianState(AvianStateKind.Descending, Position, 0f, Math.Clamp(distance / 8f, 2.5f, 6f));
                    ev = AvianEvent.Descending;
                }
                (target, follow, beat) = (RoamTarget(), 1.2f, 1.1f);
                break;
            case AvianStateKind.Descending:
            {
                float t = s.T + dt;
                Vector3 goal = HoverPoint(head);
                Vector3 bulge = new Vector3(goal.X, MathF.Max(s.From.Y, goal.Y + 4f), goal.Z) * 0.5f + s.From * 0.5f;
                Vector3 p = Curve(s.From, bulge, goal, Ease(t / s.Duration));
                if (t >= s.Duration)
                {
                    State = new AvianState(AvianStateKind.Hovering, default, 0f, 0f);
                    ev = AvianEvent.Arrived;
                }
                else
                {
                    State = s with { T = t };
                }
                (target, follow, beat) = (p, 12f, 1.8f);
                break;
            }
            case AvianStateKind.Hovering:
                (target, follow, beat) = (HoverPoint(head) + Vector3.UnitY * 0.05f * MathF.Sin(WingPhase * MathF.Tau), 3f, 2.4f);
                break;
            case AvianStateKind.CarryingAway:
            {
                float t = s.T + dt;
                Vector3 outward = Glam.NormalizeOr(new Vector3(s.From.X - head.X, 0f, s.From.Z - head.Z), new Vector3(0f, 0f, -1f));
                Vector3 goal = player + outward * AwayDistance + Vector3.UnitY * AwayAltitude;
                Vector3 p = Curve(s.From, s.From + outward * 15f + Vector3.UnitY * 6f, goal, Ease(t / CarryTime));
                if (t >= CarryTime)
                {
                    State = new AvianState(AvianStateKind.Away, default, 0f, 0f);
                    ev = AvianEvent.OutOfSight;
                }
                else
                {
                    State = s with { T = t };
                }
                (target, follow, beat) = (p, 12f, 2f);
                break;
            }
            case AvianStateKind.Away:
            {
                float t = s.T + dt;
                if (t >= AwayTime)
                {
                    Carrying = null;
                    State = new AvianState(AvianStateKind.Returning, Position, 0f, 0f);
                }
                else
                {
                    State = s with { T = t };
                }
                (target, follow, beat) = (Position, 0f, 1.2f);
                break;
            }
            default:
            {
                float t = s.T + dt;
                if (_wanted)
                {
                    float distance = Glam.Distance(Position, HoverPoint(head));
                    _hoverHeading = gazeHeading;
                    State = new AvianState(AvianStateKind.Descending, Position, 0f, Math.Clamp(distance / 8f, 2.5f, 6f));
                    ev = AvianEvent.Descending;
                    (target, follow, beat) = (Position, 12f, 1.8f);
                }
                else
                {
                    Vector3 goal = RoamTarget();
                    Vector3 p = Glam.Lerp(s.From, goal, Ease(t / ReturnTime));
                    if (t >= ReturnTime)
                    {
                        State = new AvianState(AvianStateKind.Roaming, default, 0f, 0f);
                        ev = AvianEvent.Back;
                    }
                    else
                    {
                        State = s with { T = t };
                    }
                    (target, follow, beat) = (p, 12f, 1.4f);
                }
                break;
            }
        }
        if (follow > 0f)
        {
            Vector3 step = (target - Position) * (1f - MathF.Exp(-dt * follow));
            if (State.Kind == AvianStateKind.Roaming)
            {
                step = Glam.ClampLengthMax(step, RoamMaxSpeed * dt);
            }
            Position += step;
        }
        if (dt > 0f)
        {
            Velocity = Glam.Div(Position - before, dt);
        }
        // Face the way She flies, or the player while hovering.
        bool arriving = State.Kind == AvianStateKind.Descending && State.T > State.Duration * 0.5f;
        bool facePlayer = State.Kind == AvianStateKind.Hovering || arriving;
        Vector3? face;
        if (facePlayer)
        {
            face = new Vector3(head.X - Position.X, 0f, head.Z - Position.Z);
        }
        else
        {
            var v = new Vector3(Velocity.X, 0f, Velocity.Z);
            face = Glam.Length(v) > 0.3f ? v : null;
        }
        if (face is Vector3 d && Glam.Length(d) > 1e-3f)
        {
            float want = MathF.Atan2(-d.X, -d.Z);
            float rate = facePlayer ? 6f : 3f;
            Heading = Glam.WrapAngle(Heading + Glam.WrapAngle(want - Heading) * (1f - MathF.Exp(-dt * rate)));
        }
        // Wings: now and then a glide while roaming.
        if (State.Kind == AvianStateKind.Roaming)
        {
            _glideLeft -= dt;
            if (_glideLeft < -_rng.Range(6f, 14f))
            {
                _glideLeft = _rng.Range(2f, 4f);
            }
        }
        else
        {
            _glideLeft = 0f;
        }
        bool gliding = _glideLeft > 0f;
        float amplitude = gliding ? 0.15f : 1f;
        FlapAmplitude += (amplitude - FlapAmplitude) * (1f - MathF.Exp(-dt * 2f));
        BeatRate = beat * (gliding ? 0.3f : 1f);
        WingPhase = Glam.Fract(WingPhase + BeatRate * dt);
        return ev;
    }
}
