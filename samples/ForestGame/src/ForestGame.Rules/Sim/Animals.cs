using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Sim;

/// <summary>What an animal is doing.</summary>
public enum ActivityKind
{
    /// <summary>Standing (or sitting) still for a while.</summary>
    Idle,
    /// <summary>Turning in place towards a heading.</summary>
    Turn,
    /// <summary>Walking (bunnies: hopping) to a spot.</summary>
    Walk,
    /// <summary>A small hop in place.</summary>
    Hop,
    /// <summary>Held by the player.</summary>
    Held,
    /// <summary>Handed to the Avian (no longer in the forest).</summary>
    Gone,
}

/// <summary>What an animal is doing, with the activity's own state.</summary>
/// <param name="Kind">The activity.</param>
/// <param name="Value">Idle: seconds left; Turn: the heading to reach, radians; Hop: seconds into the hop.</param>
/// <param name="Target">Walk: where to (y = 0).</param>
public readonly record struct Activity(ActivityKind Kind, float Value, Vector3 Target)
{
    /// <summary>Standing still for <paramref name="left"/> seconds.</summary>
    /// <param name="left">Seconds left.</param>
    /// <returns>The activity.</returns>
    public static Activity Idle(float left) => new Activity(ActivityKind.Idle, left, default);

    /// <summary>Turning in place towards heading <paramref name="to"/>.</summary>
    /// <param name="to">Radians.</param>
    /// <returns>The activity.</returns>
    public static Activity Turn(float to) => new Activity(ActivityKind.Turn, to, default);

    /// <summary>Walking to <paramref name="target"/>.</summary>
    /// <param name="target">Where to (y = 0).</param>
    /// <returns>The activity.</returns>
    public static Activity Walk(Vector3 target) => new Activity(ActivityKind.Walk, 0f, target);

    /// <summary>A hop, <paramref name="t"/> seconds in.</summary>
    /// <param name="t">Seconds into the hop.</param>
    /// <returns>The activity.</returns>
    public static Activity Hop(float t) => new Activity(ActivityKind.Hop, t, default);

    /// <summary>Held by the player.</summary>
    public static Activity Held => new Activity(ActivityKind.Held, 0f, default);

    /// <summary>Handed to the Avian.</summary>
    public static Activity Gone => new Activity(ActivityKind.Gone, 0f, default);

    /// <summary>A short name, for logs and tests.</summary>
    public string Name => Kind switch
    {
        ActivityKind.Idle => "idle",
        ActivityKind.Turn => "turn",
        ActivityKind.Walk => "walk",
        ActivityKind.Hop => "hop",
        ActivityKind.Held => "held",
        _ => "gone",
    };
}

/// <summary>
/// One animal: never afraid of the player and never fleeing; it wanders lazily around a home
/// spot (slow walks, pauses, turning in place, small hops) and calls now and then, so the
/// player can find it by ear.
/// </summary>
public sealed class Animal : IEquatable<Animal>
{
    /// <summary>How far from its home an animal wanders, metres.</summary>
    public const float HomeRadius = 6f;
    /// <summary>How high a hop goes, as a fraction of the animal's height.</summary>
    public const float HopHeight = 0.5f;
    /// <summary>How long one hop takes, seconds.</summary>
    public const float HopTime = 0.35f;
    /// <summary>How fast an animal turns in place, radians per second.</summary>
    public const float TurnRate = 1.6f;

    private Rng _rng;

    internal Animal(uint id, Species species, uint variant, Vector3 position, float heading, Activity activity, Vector3 home, float nextCall, Rng rng)
    {
        Id = id;
        Species = species;
        Variant = variant;
        Position = position;
        Heading = heading;
        Activity = activity;
        Home = home;
        NextCall = nextCall;
        _rng = rng;
    }

    /// <summary>Its number (stable for the forest's life).</summary>
    public uint Id { get; }

    /// <summary>Its species.</summary>
    public Species Species { get; }

    /// <summary>Which of the species' looks (variant) it has.</summary>
    public uint Variant { get; }

    /// <summary>Where it is: on the ground (y = height of a hop), or in the hands.</summary>
    public Vector3 Position { get; set; }

    /// <summary>Which way it faces: heading (yaw, radians, positive turning left; 0 = north).</summary>
    public float Heading { get; set; }

    /// <summary>What it does.</summary>
    public Activity Activity { get; set; }

    /// <summary>The spot it wanders around.</summary>
    public Vector3 Home { get; private set; }

    /// <summary>Seconds until its next call.</summary>
    public float NextCall { get; private set; }

    /// <summary>Progress of a bunny's hopping gait or a walk cycle, 0 to 1 (for animation).</summary>
    public float Gait { get; private set; }

    /// <summary>The heading (radians, positive left, 0 = -Z) of a horizontal direction.</summary>
    /// <param name="d">The direction.</param>
    /// <returns>atan2(-x, -z).</returns>
    public static float HeadingTo(Vector3 d) => MathF.Atan2(-d.X, -d.Z);

    /// <summary>Whether it is still in the forest (not handed over).</summary>
    public bool Present => Activity.Kind != ActivityKind.Gone;

    /// <summary>Where its body's middle is (for reach tests and sound).</summary>
    public Vector3 BodyCenter => Activity.Kind == ActivityKind.Held
        ? Position
        : Position + Vector3.UnitY * (Species.Height() * 0.6f);

    /// <summary>A copy in the same state (its random stream included).</summary>
    /// <returns>The copy.</returns>
    public Animal Clone()
    {
        var a = (Animal)MemberwiseClone();
        a._rng = _rng.Clone();
        return a;
    }

    /// <summary>Advances its wandering by <paramref name="dt"/> seconds.</summary>
    /// <param name="dt">Seconds.</param>
    /// <param name="forest">The forest it lives in.</param>
    /// <returns>True when it calls now.</returns>
    public bool Update(float dt, Forest forest)
    {
        if (Activity.Kind == ActivityKind.Held || Activity.Kind == ActivityKind.Gone)
        {
            return false;
        }
        NextCall -= dt;
        bool calls = NextCall <= 0f;
        if (calls)
        {
            (float a, float b) = Species.CallInterval();
            NextCall = _rng.Range(a, b);
        }
        switch (Activity.Kind)
        {
            case ActivityKind.Idle:
            {
                float left = Activity.Value - dt;
                Activity = left > 0f ? Activity.Idle(left) : Choose(forest);
                break;
            }
            case ActivityKind.Turn:
            {
                float to = Activity.Value;
                float d = Glam.WrapAngle(to - Heading);
                float step = TurnRate * dt;
                if (MathF.Abs(d) <= step)
                {
                    Heading = to;
                    Activity = Activity.Idle(_rng.Range(0.3f, 1.2f));
                }
                else
                {
                    Heading = Glam.WrapAngle(Heading + step * Glam.Signum(d));
                }
                break;
            }
            case ActivityKind.Walk:
            {
                Vector3 target = Activity.Target;
                Vector3 to = target - new Vector3(Position.X, 0f, Position.Z);
                var d = new Vector3(to.X, 0f, to.Z);
                float distance = Glam.Length(d);
                // Face the way it goes, turning gently.
                float want = HeadingTo(d);
                float turn = Glam.WrapAngle(want - Heading);
                Heading = Glam.WrapAngle(Heading + Math.Clamp(turn, -TurnRate * 1.5f * dt, TurnRate * 1.5f * dt));
                float speed = Species.WalkSpeed() * (MathF.Abs(turn) > 0.8f ? 0.2f : 1f);
                float step = speed * dt;
                Gait = Glam.Fract(Gait + dt / (Species == Species.Bunny ? HopTime : 0.9f));
                if (distance <= step)
                {
                    Position = new Vector3(target.X, 0f, target.Z);
                    Activity = Activity.Idle(_rng.Range(1f, 4.5f));
                }
                else
                {
                    Vector3 next = Position + Glam.Div(d, distance) * step;
                    var ground = new Vector2(next.X, next.Z);
                    if (forest.Blocked(ground, Species.Length() * 0.4f))
                    {
                        Activity = Activity.Idle(_rng.Range(0.5f, 1.5f));
                    }
                    else
                    {
                        // A bunny's walk is a run of hops.
                        float hop = Species == Species.Bunny
                            ? MathF.Sin(Gait * MathF.PI) * Species.Height() * HopHeight
                            : 0f;
                        Position = new Vector3(next.X, hop, next.Z);
                    }
                }
                break;
            }
            case ActivityKind.Hop:
            {
                float t = Activity.Value + dt;
                if (t >= HopTime)
                {
                    Position = new Vector3(Position.X, 0f, Position.Z);
                    Activity = Activity.Idle(_rng.Range(0.5f, 2f));
                }
                else
                {
                    Position = new Vector3(Position.X, MathF.Sin(t / HopTime * MathF.PI) * Species.Height() * HopHeight, Position.Z);
                    Activity = Activity.Hop(t);
                }
                break;
            }
        }
        if (Activity.Kind == ActivityKind.Idle || Activity.Kind == ActivityKind.Turn)
        {
            Position = new Vector3(Position.X, 0f, Position.Z);
        }
        return calls;
    }

    /// <summary>The next thing to do after a pause.</summary>
    private Activity Choose(Forest forest)
    {
        float roll = _rng.Unit();
        if (roll < 0.15f)
        {
            return Activity.Hop(0f);
        }
        if (roll < 0.4f)
        {
            return Activity.Turn(Glam.WrapAngle(Heading + _rng.Range(-2f, 2f)));
        }
        if (roll < 0.55f)
        {
            return Activity.Idle(_rng.Range(1.5f, 5f));
        }
        // A short walk to a free spot near home.
        for (int i = 0; i < 12; i++)
        {
            float a = _rng.Range(0f, MathF.Tau);
            float r = _rng.Range(0f, HomeRadius);
            Vector3 p = Home + new Vector3(MathF.Cos(a) * r, 0f, MathF.Sin(a) * r);
            float step = Glam.Length(new Vector2(p.X - Position.X, p.Z - Position.Z));
            if (step > 0.6f && step < 4f && !forest.Blocked(new Vector2(p.X, p.Z), Species.Length() * 0.5f))
            {
                return Activity.Walk(new Vector3(p.X, 0f, p.Z));
            }
        }
        return Activity.Idle(1f);
    }

    /// <summary>
    /// Puts it down at <paramref name="at"/> (on the ground, nudged out of anything solid),
    /// facing <paramref name="heading"/>; it wanders on from there.
    /// </summary>
    /// <param name="at">Where (y ignored).</param>
    /// <param name="heading">Radians.</param>
    /// <param name="forest">The forest.</param>
    public void SetDown(Vector3 at, float heading, Forest forest)
    {
        var p = new Vector2(at.X, at.Z);
        for (int i = 0; i < 20; i++)
        {
            if (!forest.Blocked(p, Species.Length() * 0.4f))
            {
                break;
            }
            Vector2 c = Vector2.Zero;
            float best = float.PositiveInfinity;
            bool any = false;
            foreach (Collider k in forest.Colliders)
            {
                float d = Glam.Length(k.Center - p);
                if (!any || d < best)
                {
                    best = d;
                    c = k.Center;
                    any = true;
                }
            }
            p += Glam.NormalizeOr(p - c, Vector2.UnitX) * 0.25f;
            p = Glam.Clamp(p, new Vector2(-WorldConstants.ForestHalf + 4f), new Vector2(WorldConstants.ForestHalf - 4f));
        }
        Position = new Vector3(p.X, 0f, p.Y);
        Home = Position;
        Heading = heading;
        Activity = Activity.Idle(_rng.Range(1.5f, 3f));
    }

    /// <summary>
    /// Places every species' animals in <paramref name="forest"/>: two starters (a bunny and a
    /// raccoon) a few metres from the start in its clearing, the rest in the other clearings,
    /// along the paths and in the woods, at least 9 m from the start.
    /// </summary>
    /// <param name="forest">The forest.</param>
    /// <param name="seed">The game's seed.</param>
    /// <returns>The animals, numbered from 0.</returns>
    public static List<Animal> Populate(Forest forest, ulong seed)
    {
        var rng = new Rng(seed ^ 0xa11e_5eedUL);
        var animals = new List<Animal>();
        void Add(Species species, Vector3 at)
        {
            (float a, float b) = species.CallInterval();
            uint id = (uint)animals.Count;
            uint variant = (uint)rng.Below(2);
            float heading = rng.Range(-3.1f, 3.1f);
            Activity activity = Activity.Idle(rng.Range(0.5f, 3f));
            float nextCall = rng.Range(0.5f, MathF.Max(a, b) * 0.6f);
            Rng own = rng.Fork();
            animals.Add(new Animal(id, species, variant, at, heading, activity, at, nextCall, own));
        }
        // Starters, in front-left and front-right of the start (north is -Z).
        var starters = new[] { (Species.Bunny, new Vector3(-2.5f, 0f, -4.5f)), (Species.Raccoon, new Vector3(3.5f, 0f, -5f)) };
        foreach ((Species s, Vector3 at) in starters)
        {
            Add(s, at);
        }
        var wanted = new List<Species>();
        foreach (Species s in SpeciesInfo.All)
        {
            int already = starters.Count(k => k.Item1 == s);
            for (int k = already; k < s.Count(); k++)
            {
                wanted.Add(s);
            }
        }
        for (int i = 0; i < wanted.Count; i++)
        {
            Species species = wanted[i];
            for (int attempt = 0; attempt < 200; attempt++)
            {
                // Half near clearings and paths (easy to reach), half anywhere.
                Vector2 p;
                if (i % 2 == 0 && forest.Clearings.Count > 1)
                {
                    Clearing c = forest.Clearings[1 + rng.Below(forest.Clearings.Count - 1)];
                    float ox = rng.Range(-1f, 1f);
                    float oz = rng.Range(-1f, 1f);
                    p = c.Center + new Vector2(ox, oz) * c.Radius;
                }
                else
                {
                    float px = rng.Range(-WorldConstants.ForestHalf + 8f, WorldConstants.ForestHalf - 8f);
                    float pz = rng.Range(-WorldConstants.ForestHalf + 8f, WorldConstants.ForestHalf - 8f);
                    p = new Vector2(px, pz);
                }
                bool spaced = animals.All(a => Glam.Distance(new Vector2(a.Position.X, a.Position.Z), p) > 3f);
                if (Glam.Length(p) > WorldConstants.StartClearing + 2f && !forest.Blocked(p, species.Length() * 0.6f) && (spaced || attempt > 150))
                {
                    Add(species, new Vector3(p.X, 0f, p.Y));
                    break;
                }
            }
        }
        return animals;
    }

    /// <inheritdoc />
    public bool Equals(Animal other)
        => other != null && other.Id == Id && other.Species == Species && other.Variant == Variant && other.Position == Position
           && other.Heading == Heading && other.Activity == Activity && other.Home == Home && other.NextCall == NextCall
           && other.Gait == Gait && other._rng.Equals(_rng);

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is Animal other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Id, Position, Heading);
}
