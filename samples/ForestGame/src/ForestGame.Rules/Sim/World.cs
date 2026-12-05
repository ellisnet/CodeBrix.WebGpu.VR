using System;
using System.Collections.Generic;
using System.Linq;
using System.Numerics;
using ForestGame.Rules.Maths;

namespace ForestGame.Rules.Sim;

/// <summary>
/// The constants of the world. World axes: +X east, +Y up, -Z north; the ground at y = 0;
/// metres. The player starts in the middle of the start clearing at the origin, looking north.
/// </summary>
public static class WorldConstants
{
    /// <summary>Half the side of the square forest, metres.</summary>
    public const float ForestHalf = 60f;
    /// <summary>The player keeps this far inside the forest's edge, metres.</summary>
    public const float EdgeMargin = 3f;
    /// <summary>Radius of the start clearing, metres.</summary>
    public const float StartClearing = 7f;
    /// <summary>The player's body radius for collisions, metres.</summary>
    public const float PlayerRadius = 0.25f;
    /// <summary>Half the width of a path, metres.</summary>
    public const float PathHalfWidth = 1.3f;
    /// <summary>How far the player may wander in a temple, metres from its centre.</summary>
    public const float TempleBounds = 45f;
    /// <summary>
    /// The forest's tree spacing (a jittered grid), metres; <see cref="TreeKeep"/> is the share of
    /// grid points that get a tree (some 170 trees; the tests accept 150 to 300).
    /// </summary>
    public const float TreeSpacing = 6f;
    /// <summary>See <see cref="TreeSpacing"/>.</summary>
    public const float TreeKeep = 0.5f;

    /// <summary>Where the player stands when arriving at a temple: south of its centre, looking north at it.</summary>
    public static readonly Vector3 TempleArrival = new Vector3(0f, 0f, 34f);

    /// <summary>
    /// The tree models of each kind, in the order the visuals load them: trunk radius 0.75 m
    /// above the ground and height, metres, at model scale (measured from the models).
    /// </summary>
    public static readonly (TreeKind Kind, (float Trunk, float Height)[] Models)[] TreeModels =
    {
        (TreeKind.DouglasFir, new[] { (0.438f, 30.0f), (0.988f, 50.6f), (0.424f, 29.9f), (0.229f, 19.4f) }),
        (TreeKind.RedCedar, new[] { (0.530f, 27.3f), (1.083f, 44.0f) }),
        (TreeKind.BigleafMaple, new[] { (0.211f, 18.3f), (0.438f, 26.5f) }),
        (TreeKind.RedAlder, new[] { (0.242f, 19.2f), (0.395f, 26.8f) }),
    };

    /// <summary>
    /// The floor-detail models of the kinds that are drawn sized to the game (boulders, logs, stumps), in the order the
    /// visuals load them (a detail's variant picks one modulo their count): each model's largest extent and the
    /// height of its top above its ground, metres, at model scale (measured from the models; a test checks them).
    /// </summary>
    public static readonly (DetailKind Kind, (float Extent, float Top)[] Models)[] DetailModels =
    {
        (DetailKind.Boulder, new[] { (1.3873f, 0.8037f), (1.6717f, 1.0146f), (1.6914f, 1.2245f) }),
        (DetailKind.Log, new[] { (3.3964f, 0.7041f), (4.0484f, 0.7893f) }),
        (DetailKind.Stump, new[] { (1.5816f, 1.0466f), (1.6008f, 1.2611f) }),
    };

    /// <summary>
    /// The scale a floor detail's model is drawn at: boulders, logs and stumps sized to the game's size (twice
    /// <paramref name="size"/> across their largest extent, within limits), ferns as modelled.
    /// </summary>
    /// <param name="kind">The detail's kind.</param>
    /// <param name="size">Its size (<see cref="Detail.Size"/>).</param>
    /// <param name="extent">The model's largest extent, metres.</param>
    /// <returns>The scale.</returns>
    public static float DetailScale(DetailKind kind, float size, float extent) => kind switch
    {
        DetailKind.Boulder => Math.Clamp(2f * size / extent, 0.4f, 2.5f),
        DetailKind.Log => Math.Clamp(2f * size / extent, 0.4f, 2f),
        DetailKind.Stump => Math.Clamp(2f * size / extent, 0.5f, 2f),
        _ => 1f,
    };

    /// <summary>The height of a floor detail's top above the ground as drawn, metres (0 for a fern).</summary>
    /// <param name="kind">The detail's kind.</param>
    /// <param name="size">Its size.</param>
    /// <param name="variant">Its variant.</param>
    /// <returns>Metres.</returns>
    public static float DetailTop(DetailKind kind, float size, uint variant)
    {
        foreach ((DetailKind k, (float Extent, float Top)[] models) in DetailModels)
        {
            if (k == kind)
            {
                (float extent, float top) = models[(int)(variant % (uint)models.Length)];
                return top * DetailScale(kind, size, extent);
            }
        }
        return 0f;
    }
}

/// <summary>A kind of tree (the variant drawn).</summary>
public enum TreeKind
{
    /// <summary>Douglas fir: tall, narrow, dark.</summary>
    DouglasFir,
    /// <summary>Western red cedar: tall, broad at the base.</summary>
    RedCedar,
    /// <summary>Bigleaf maple: broad crown.</summary>
    BigleafMaple,
    /// <summary>Red alder: slim, pale trunk.</summary>
    RedAlder,
}

/// <summary>A tree.</summary>
/// <param name="Position">Where its trunk stands (y = 0).</param>
/// <param name="Kind">Its kind.</param>
/// <param name="Height">Height, metres.</param>
/// <param name="TrunkRadius">Trunk radius at the ground, metres.</param>
/// <param name="Yaw">Turn about the vertical, radians.</param>
/// <param name="Variant">Which of its kind's models.</param>
/// <param name="Scale">The model's scale.</param>
public readonly record struct Tree(Vector3 Position, TreeKind Kind, float Height, float TrunkRadius, float Yaw, uint Variant, float Scale);

/// <summary>A kind of forest-floor detail.</summary>
public enum DetailKind
{
    /// <summary>A boulder (blocks walking).</summary>
    Boulder,
    /// <summary>A fallen log (blocks walking).</summary>
    Log,
    /// <summary>A tree stump.</summary>
    Stump,
    /// <summary>A fern.</summary>
    Fern,
}

/// <summary>A detail on the forest floor.</summary>
/// <param name="Kind">Its kind.</param>
/// <param name="Position">Centre on the ground.</param>
/// <param name="Size">Radius for boulders, stumps and ferns; half length for logs, metres.</param>
/// <param name="Yaw">Turn about the vertical, radians (a log's direction).</param>
/// <param name="Variant">Which of the kind's variants is drawn.</param>
public readonly record struct Detail(DetailKind Kind, Vector3 Position, float Size, float Yaw, uint Variant);

/// <summary>
/// A circle on the ground the player cannot walk into while their feet (the play space's floor) are below its
/// <paramref name="Top"/>.
/// </summary>
/// <param name="Center">Centre (x, z).</param>
/// <param name="Radius">Radius, metres.</param>
/// <param name="Top">The height of the obstacle's top above the ground, metres (a tree's height, a boulder's or
/// log's top as drawn).</param>
public readonly record struct Collider(Vector2 Center, float Radius, float Top);

/// <summary>A clearing: no trees inside.</summary>
/// <param name="Center">Centre (x, z).</param>
/// <param name="Radius">Radius, metres.</param>
public readonly record struct Clearing(Vector2 Center, float Radius);

/// <summary>
/// The forest, generated from a seed: trees, boulders, logs, stumps and ferns on the ground,
/// with a start clearing, other clearings and paths between them kept free; and where the
/// player may walk.
/// </summary>
public sealed class Forest : IEquatable<Forest>
{
    private Forest(ulong seed, List<Tree> trees, List<Detail> details, List<Clearing> clearings, List<(Vector2, Vector2)> paths, List<Collider> colliders)
    {
        Seed = seed;
        Trees = trees;
        Details = details;
        Clearings = clearings;
        Paths = paths;
        Colliders = colliders;
    }

    /// <summary>The seed it was made from.</summary>
    public ulong Seed { get; }

    /// <summary>Its trees.</summary>
    public IReadOnlyList<Tree> Trees { get; }

    /// <summary>Its floor details.</summary>
    public IReadOnlyList<Detail> Details { get; }

    /// <summary>Its clearings; the first is the start clearing at the origin.</summary>
    public IReadOnlyList<Clearing> Clearings { get; }

    /// <summary>Its paths: segments (x, z) from one clearing to another.</summary>
    public IReadOnlyList<(Vector2 A, Vector2 B)> Paths { get; }

    /// <summary>What blocks walking (trunks, boulders, logs as chains of circles).</summary>
    public IReadOnlyList<Collider> Colliders { get; }

    /// <summary>The distance from a point to a segment.</summary>
    /// <param name="p">The point.</param>
    /// <param name="a">The segment's start.</param>
    /// <param name="b">The segment's end.</param>
    /// <returns>Metres.</returns>
    public static float SegmentDistance(Vector2 p, Vector2 a, Vector2 b)
    {
        Vector2 ab = b - a;
        float t = Math.Clamp(Glam.Dot(p - a, ab) / MathF.Max(Glam.Dot(ab, ab), 1e-9f), 0f, 1f);
        return Glam.Length(a + ab * t - p);
    }

    /// <summary>Generates the forest for <paramref name="seed"/> (the same seed gives the same forest).</summary>
    /// <param name="seed">The seed.</param>
    /// <returns>The forest.</returns>
    public static Forest Generate(ulong seed)
    {
        const float half = WorldConstants.ForestHalf;
        var rng = new Rng(seed);
        var clearings = new List<Clearing> { new Clearing(Vector2.Zero, WorldConstants.StartClearing) };
        // Other clearings spread around the forest, not too close to each other.
        int attempts = 0;
        while (clearings.Count < 8 && attempts < 400)
        {
            attempts++;
            float cx = rng.Range(-48f, 48f);
            float cz = rng.Range(-48f, 48f);
            var c = new Vector2(cx, cz);
            float r = rng.Range(4f, 8f);
            if (clearings.All(k => Glam.Length(k.Center - c) > k.Radius + r + 10f))
            {
                clearings.Add(new Clearing(c, r));
            }
        }
        // Paths: from the start to each clearing, with a bend in the middle; and a ring between
        // neighbours by angle.
        var paths = new List<(Vector2, Vector2)>();
        foreach (Clearing c in clearings.Skip(1))
        {
            float mx = rng.Range(-6f, 6f);
            float mz = rng.Range(-6f, 6f);
            Vector2 mid = c.Center * 0.5f + new Vector2(mx, mz);
            paths.Add((Vector2.Zero, mid));
            paths.Add((mid, c.Center));
        }
        List<Vector2> byAngle = clearings.Skip(1).Select(c => c.Center).OrderBy(v => MathF.Atan2(v.Y, v.X)).ToList();
        for (int i = 0; i < byAngle.Count; i++)
        {
            Vector2 a = byAngle[i];
            Vector2 b = byAngle[(i + 1) % byAngle.Count];
            if (Glam.Length(a - b) < 45f)
            {
                paths.Add((a, b));
            }
        }
        bool Open(Vector2 p, float margin)
            => clearings.Any(c => Glam.Length(p - c.Center) < c.Radius + margin)
               || paths.Any(s => SegmentDistance(p, s.Item1, s.Item2) < WorldConstants.PathHalfWidth + margin);
        // Trees on a jittered grid, kept out of the clearings and paths.
        var trees = new List<Tree>();
        const float spacing = WorldConstants.TreeSpacing;
        int n = (int)(2f * half / spacing);
        for (int i = 0; i <= n; i++)
        {
            for (int j = 0; j <= n; j++)
            {
                var grid = new Vector2(-half + i * spacing, -half + j * spacing);
                float jx = rng.Range(-0.4f * spacing, 0.4f * spacing);
                float jz = rng.Range(-0.4f * spacing, 0.4f * spacing);
                Vector2 p = grid + new Vector2(jx, jz);
                bool keep = rng.Chance(WorldConstants.TreeKeep);
                float pick = rng.Unit();
                float size = rng.Unit();
                float yaw = rng.Range(0f, MathF.Tau);
                if (!keep || Open(p, 1f) || MathF.Abs(p.X) > half + 4f || MathF.Abs(p.Y) > half + 4f)
                {
                    continue;
                }
                TreeKind kind = pick < 0.45f ? TreeKind.DouglasFir
                    : pick < 0.7f ? TreeKind.RedCedar
                    : pick < 0.87f ? TreeKind.BigleafMaple
                    : TreeKind.RedAlder;
                // The model and its scale: the trunk that blocks walking is the model's own.
                (float Trunk, float Height)[] models = WorldConstants.TreeModels.First(m => m.Kind == kind).Models;
                int variant = Math.Min((int)(size * models.Length), models.Length - 1);
                float scale = 0.85f + 0.25f * Glam.Fract(size * 7.31f);
                (float trunk, float height) = models[variant];
                trees.Add(new Tree(new Vector3(p.X, 0f, p.Y), kind, height * scale, trunk * scale, yaw, (uint)variant, scale));
            }
        }
        var colliders = trees.Select(t => new Collider(new Vector2(t.Position.X, t.Position.Z), t.TrunkRadius, t.Height)).ToList();
        // Floor details: boulders and logs off the paths and clearings (they block walking),
        // stumps anywhere off the paths, ferns in clusters everywhere but the clearing middles.
        var details = new List<Detail>();
        bool FreeOf(Vector2 p, float r) => colliders.All(c => Glam.Length(c.Center - p) > c.Radius + r + 0.3f);
        void Place(int count, DetailKind kind)
        {
            int placed = 0;
            int tries = 0;
            while (placed < count && tries < count * 40)
            {
                tries++;
                float px = rng.Range(-half, half);
                float pz = rng.Range(-half, half);
                var p = new Vector2(px, pz);
                float yaw = rng.Range(0f, MathF.Tau);
                uint variant = (uint)rng.Below(3);
                float size = kind switch
                {
                    DetailKind.Boulder => rng.Range(0.4f, 1.3f),
                    DetailKind.Log => rng.Range(1.5f, 4f),
                    DetailKind.Stump => rng.Range(0.25f, 0.55f),
                    _ => rng.Range(0.3f, 0.7f),
                };
                bool blocking = kind == DetailKind.Boulder || kind == DetailKind.Log;
                float reach = size;
                if ((blocking || kind == DetailKind.Stump) && Open(p, reach + 0.5f))
                {
                    continue;
                }
                if (kind == DetailKind.Fern && clearings.Any(c => Glam.Length(p - c.Center) < c.Radius * 0.6f))
                {
                    continue;
                }
                if (kind != DetailKind.Fern && !FreeOf(p, reach))
                {
                    continue;
                }
                float top = WorldConstants.DetailTop(kind, size, variant);
                if (kind == DetailKind.Boulder)
                {
                    colliders.Add(new Collider(p, size, top));
                }
                else if (kind == DetailKind.Log)
                {
                    var dir = new Vector2(MathF.Cos(yaw), -MathF.Sin(yaw));
                    int steps = (int)MathF.Ceiling(size / 0.35f);
                    for (int k = -steps; k <= steps; k++)
                    {
                        colliders.Add(new Collider(p + dir * (k * size / steps), 0.35f, top));
                    }
                }
                details.Add(new Detail(kind, new Vector3(p.X, 0f, p.Y), size, yaw, variant));
                placed++;
            }
        }
        Place(45, DetailKind.Boulder);
        Place(30, DetailKind.Log);
        Place(35, DetailKind.Stump);
        // Ferns: clusters of 4 to 9.
        int clusters = 0;
        while (clusters < 70)
        {
            clusters++;
            float cx = rng.Range(-half, half);
            float cz = rng.Range(-half, half);
            var c = new Vector2(cx, cz);
            if (clearings.Any(k => Glam.Length(c - k.Center) < k.Radius * 0.6f))
            {
                continue;
            }
            int count = 4 + rng.Below(6);
            for (int k = 0; k < count; k++)
            {
                float dx = rng.Range(-2f, 2f);
                float dz = rng.Range(-2f, 2f);
                Vector2 p = c + new Vector2(dx, dz);
                float size = rng.Range(0.3f, 0.7f);
                float yaw = rng.Range(0f, MathF.Tau);
                uint variant = (uint)rng.Below(3);
                details.Add(new Detail(DetailKind.Fern, new Vector3(p.X, 0f, p.Y), size, yaw, variant));
            }
        }
        return new Forest(seed, trees, details, clearings, paths, colliders);
    }

    /// <summary>
    /// Whether a body of <paramref name="radius"/> at <paramref name="p"/> (x, z) would overlap
    /// something that blocks walking or leave the forest.
    /// </summary>
    /// <param name="p">The place (x, z).</param>
    /// <param name="radius">The body's radius, metres.</param>
    /// <returns>True when blocked.</returns>
    public bool Blocked(Vector2 p, float radius)
    {
        const float limit = WorldConstants.ForestHalf - WorldConstants.EdgeMargin;
        if (MathF.Abs(p.X) > limit || MathF.Abs(p.Y) > limit)
        {
            return true;
        }
        foreach (Collider c in Colliders)
        {
            if (Glam.Length(c.Center - p) < c.Radius + radius)
            {
                return true;
            }
        }
        return false;
    }

    /// <summary>
    /// Where the player's head may go when it wants to move from <paramref name="from"/> to
    /// <paramref name="to"/> (world; heights kept): pushed out of trunks, boulders and logs
    /// (sliding along them) and kept inside the forest.
    /// </summary>
    /// <param name="from">Where the head is.</param>
    /// <param name="to">Where it wants to go.</param>
    /// <returns>Where it may go.</returns>
    public Vector3 Constrain(Vector3 from, Vector3 to) => Constrain(from, to, Colliders);

    /// <summary>
    /// Where the player's head may go when it wants to move from <paramref name="from"/> to <paramref name="to"/>
    /// (world; heights kept) among <paramref name="colliders"/> (those that block at the player's altitude), kept
    /// inside the forest.
    /// </summary>
    /// <param name="from">Where the head is.</param>
    /// <param name="to">Where it wants to go.</param>
    /// <param name="colliders">What blocks.</param>
    /// <returns>Where it may go.</returns>
    public static Vector3 Constrain(Vector3 from, Vector3 to, IReadOnlyList<Collider> colliders)
    {
        var p = new Vector2(to.X, to.Z);
        for (int pass = 0; pass < 3; pass++)
        {
            foreach (Collider c in colliders)
            {
                Vector2 d = p - c.Center;
                float min = c.Radius + WorldConstants.PlayerRadius;
                float len = Glam.Length(d);
                if (len < min)
                {
                    Vector2 dir = len > 1e-5f ? Glam.Div(d, len) : Glam.NormalizeOr(new Vector2(from.X, from.Z) - c.Center, Vector2.UnitX);
                    p = c.Center + dir * min;
                }
            }
        }
        const float limit = WorldConstants.ForestHalf - WorldConstants.EdgeMargin;
        return new Vector3(Math.Clamp(p.X, -limit, limit), to.Y, Math.Clamp(p.Y, -limit, limit));
    }

    /// <summary>
    /// The top of the tallest obstacle whose footprint (its radius plus the player's) holds a player standing at
    /// <paramref name="p"/> and whose top is not above <paramref name="altitude"/> (0: none - the ground): where a
    /// player coming down there stops.
    /// </summary>
    /// <param name="p">The player's place (x, z).</param>
    /// <param name="altitude">The player's feet above the ground, metres.</param>
    /// <returns>Metres above the ground.</returns>
    public float SupportAt(Vector2 p, float altitude)
    {
        float support = 0f;
        foreach (Collider c in Colliders)
        {
            if (c.Top <= altitude && c.Top > support && Glam.Length(c.Center - p) < c.Radius + WorldConstants.PlayerRadius)
            {
                support = c.Top;
            }
        }
        return support;
    }

    /// <summary>Where the player may go inside a temple's grounds (see <see cref="Walls"/>).</summary>
    /// <param name="from">Where the head is.</param>
    /// <param name="to">Where it wants to go.</param>
    /// <param name="walls">The temple's walls when known; null: walk-through.</param>
    /// <returns>Where it may go: within <see cref="WorldConstants.TempleBounds"/> of the centre and not into walls.</returns>
    public static Vector3 ConstrainInTemple(Vector3 from, Vector3 to, Walls walls)
    {
        var p = new Vector2(to.X, to.Z);
        if (Glam.Length(p) > WorldConstants.TempleBounds)
        {
            p = Glam.Normalize(p) * WorldConstants.TempleBounds;
        }
        if (walls != null)
        {
            p = walls.Constrain(new Vector2(from.X, from.Z), p, WorldConstants.PlayerRadius);
        }
        return new Vector3(p.X, to.Y, p.Y);
    }

    /// <inheritdoc />
    public bool Equals(Forest other)
        => other != null && other.Seed == Seed && Trees.SequenceEqual(other.Trees) && Details.SequenceEqual(other.Details)
           && Clearings.SequenceEqual(other.Clearings) && Paths.SequenceEqual(other.Paths) && Colliders.SequenceEqual(other.Colliders);

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is Forest other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(Seed, Trees.Count, Details.Count);
}

/// <summary>
/// One of the four temples the player may be transported to. Their names are used exactly as
/// their designer gave them; they are not described here.
/// </summary>
public enum Temple
{
    /// <summary>T05.</summary>
    T05,
    /// <summary>T06.</summary>
    T06,
    /// <summary>T07.</summary>
    T07,
    /// <summary>T08.</summary>
    T08,
}

/// <summary>The temples' codes and names.</summary>
public static class TempleInfo
{
    /// <summary>All four.</summary>
    public static readonly Temple[] All = { Temple.T05, Temple.T06, Temple.T07, Temple.T08 };

    /// <summary>The temple's code (T05 to T08).</summary>
    /// <param name="t">The temple.</param>
    /// <returns>Its code.</returns>
    public static string Code(this Temple t) => t switch
    {
        Temple.T05 => "T05",
        Temple.T06 => "T06",
        Temple.T07 => "T07",
        _ => "T08",
    };

    /// <summary>The temple's name, exactly as its designer gave it.</summary>
    /// <param name="t">The temple.</param>
    /// <returns>Its name.</returns>
    public static string Name(this Temple t) => t switch
    {
        Temple.T05 => "Violet Lotus of the Rain",
        Temple.T06 => "Lotus of the First Ember",
        Temple.T07 => "Aurora Shell Cathedral",
        _ => "Crown of Living Flame",
    };

    /// <summary>The temple for a code given on the command line (T05 to T08, any case).</summary>
    /// <param name="code">The code.</param>
    /// <returns>The temple, or null for an unknown code.</returns>
    public static Temple? FromCode(string code)
    {
        foreach (Temple t in All)
        {
            if (string.Equals(t.Code(), code, StringComparison.OrdinalIgnoreCase))
            {
                return t;
            }
        }
        return null;
    }
}

/// <summary>
/// A grid of ground cells that block walking (a temple's walls and columns), each with the height of its top: a cell
/// blocks a player whose feet are below its top.
/// </summary>
public sealed class Walls : IEquatable<Walls>
{
    private readonly Vector2 _origin;
    private readonly float _cell;
    private readonly int _width;
    private readonly int _depth;
    private readonly bool[] _blocked;
    private readonly float[] _top;

    /// <summary>A free grid of <paramref name="width"/> x <paramref name="depth"/> cells of <paramref name="cell"/> metres from <paramref name="origin"/> (x, z).</summary>
    /// <param name="origin">The grid's corner (x, z).</param>
    /// <param name="cell">The cell size, metres.</param>
    /// <param name="width">Cells along x.</param>
    /// <param name="depth">Cells along z.</param>
    public Walls(Vector2 origin, float cell, int width, int depth)
    {
        _origin = origin;
        _cell = cell;
        _width = width;
        _depth = depth;
        _blocked = new bool[width * depth];
        _top = new float[width * depth];
    }

    /// <summary>Nothing blocks.</summary>
    /// <returns>An empty grid.</returns>
    public static Walls Empty() => new Walls(Vector2.Zero, 1f, 0, 0);

    private int? Index(Vector2 p)
    {
        Vector2 q = Glam.Floor(Glam.Div(p - _origin, _cell));
        if (q.X >= 0f && q.Y >= 0f && (int)q.X < _width && (int)q.Y < _depth)
        {
            return (int)q.Y * _width + (int)q.X;
        }
        return null;
    }

    /// <summary>Blocks the cell holding <paramref name="p"/> at every height (its top infinitely high).</summary>
    /// <param name="p">A point (x, z).</param>
    public void Block(Vector2 p) => Block(p, float.PositiveInfinity);

    /// <summary>Blocks the cell holding <paramref name="p"/> up to at least <paramref name="top"/> (a cell keeps the highest top given).</summary>
    /// <param name="p">A point (x, z).</param>
    /// <param name="top">The height of what blocks there, metres above the ground.</param>
    public void Block(Vector2 p, float top)
    {
        if (Index(p) is int i)
        {
            _blocked[i] = true;
            _top[i] = MathF.Max(_top[i], top);
        }
    }

    /// <summary>The height of the top of the cell in column <paramref name="x"/> and row <paramref name="z"/> (0 for a free cell).</summary>
    /// <param name="x">The column.</param>
    /// <param name="z">The row.</param>
    /// <returns>Metres above the ground.</returns>
    public float TopOf(int x, int z) => _top[z * _width + x];

    /// <summary>The same grid with only the blocked cells <paramref name="keep"/> says (by index z * width + x) still blocking.</summary>
    /// <param name="keep">Which cells may block.</param>
    /// <returns>A new grid.</returns>
    public Walls Keeping(Func<int, bool> keep)
    {
        var w = new Walls(_origin, _cell, _width, _depth);
        for (int i = 0; i < _blocked.Length; i++)
        {
            if (_blocked[i] && keep(i))
            {
                w._blocked[i] = true;
                w._top[i] = _top[i];
            }
        }
        return w;
    }

    /// <summary>
    /// The top of the tallest blocked cell a body of <paramref name="radius"/> at <paramref name="p"/> overlaps whose
    /// top is not above <paramref name="altitude"/> (0: none): where a player coming down there stops.
    /// </summary>
    /// <param name="p">The body's centre (x, z).</param>
    /// <param name="radius">Its radius, metres.</param>
    /// <param name="altitude">The body's feet above the ground, metres.</param>
    /// <returns>Metres above the ground.</returns>
    public float SupportAt(Vector2 p, float radius, float altitude)
    {
        float support = 0f;
        if (_width == 0 || _depth == 0)
        {
            return support;
        }
        int n = (int)MathF.Ceiling(radius / _cell);
        for (int dz = -n; dz <= n; dz++)
        {
            for (int dx = -n; dx <= n; dx++)
            {
                Vector2 q = p + new Vector2(dx, dz) * _cell;
                if (Index(q) is int i && _blocked[i] && _top[i] <= altitude && _top[i] > support)
                {
                    Vector2 lo = _origin + Glam.Floor(Glam.Div(q - _origin, _cell)) * _cell;
                    Vector2 nearest = Glam.Clamp(p, lo, lo + new Vector2(_cell, _cell));
                    if (Glam.Distance(nearest, p) < radius)
                    {
                        support = _top[i];
                    }
                }
            }
        }
        return support;
    }

    /// <summary>The number of blocked cells.</summary>
    public int BlockedCells => _blocked.Count(b => b);

    /// <summary>The grid's corner (x, z).</summary>
    public Vector2 Origin => _origin;

    /// <summary>The cell size, metres.</summary>
    public float Cell => _cell;

    /// <summary>Cells along x.</summary>
    public int Width => _width;

    /// <summary>Cells along z.</summary>
    public int Depth => _depth;

    /// <summary>Whether the cell in column <paramref name="x"/> and row <paramref name="z"/> is blocked.</summary>
    /// <param name="x">The column, 0 to <see cref="Width"/> - 1.</param>
    /// <param name="z">The row, 0 to <see cref="Depth"/> - 1.</param>
    /// <returns>True when blocked.</returns>
    public bool IsBlocked(int x, int z) => _blocked[z * _width + x];

    /// <summary>The grid's area, square metres.</summary>
    internal float Area => _width * _depth * _cell * _cell;

    /// <summary>Whether a body of <paramref name="radius"/> at <paramref name="p"/> overlaps a blocked cell.</summary>
    /// <param name="p">The body's centre (x, z).</param>
    /// <param name="radius">Its radius, metres.</param>
    /// <returns>True when it overlaps.</returns>
    public bool Blocks(Vector2 p, float radius)
    {
        int n = (int)MathF.Ceiling(radius / _cell);
        for (int dz = -n; dz <= n; dz++)
        {
            for (int dx = -n; dx <= n; dx++)
            {
                Vector2 q = p + new Vector2(dx, dz) * _cell;
                // The cell's nearest point to p.
                if (Index(q) is int i && _blocked[i])
                {
                    Vector2 lo = _origin + Glam.Floor(Glam.Div(q - _origin, _cell)) * _cell;
                    Vector2 nearest = Glam.Clamp(p, lo, lo + new Vector2(_cell, _cell));
                    if (Glam.Distance(nearest, p) < radius)
                    {
                        return true;
                    }
                }
            }
        }
        return false;
    }

    /// <summary>
    /// Where a body of <paramref name="radius"/> may get moving from <paramref name="from"/> to
    /// <paramref name="to"/>: <paramref name="to"/> if free; else sliding along one axis; else
    /// staying. A body already overlapping a wall (put there by a recentre, say) may move
    /// anywhere, so it is never trapped.
    /// </summary>
    /// <param name="from">Where it is (x, z).</param>
    /// <param name="to">Where it wants to go (x, z).</param>
    /// <param name="radius">Its radius, metres.</param>
    /// <returns>Where it may go.</returns>
    public Vector2 Constrain(Vector2 from, Vector2 to, float radius)
    {
        if (!Blocks(to, radius) || Blocks(from, radius))
        {
            return to;
        }
        foreach (Vector2 slide in new[] { new Vector2(to.X, from.Y), new Vector2(from.X, to.Y) })
        {
            if (!Blocks(slide, radius))
            {
                return slide;
            }
        }
        return from;
    }

    /// <summary>Whether a body of <paramref name="radius"/> can walk from <paramref name="a"/> to <paramref name="b"/> (a search over the free cells).</summary>
    /// <param name="a">Start (x, z).</param>
    /// <param name="b">Goal (x, z).</param>
    /// <param name="radius">The body's radius.</param>
    /// <returns>True when a way exists (or a point is off the grid).</returns>
    public bool Reachable(Vector2 a, Vector2 b, float radius)
    {
        if (Index(a) is not int start || Index(b) is not int goal)
        {
            return true;
        }
        Vector2 Centre(int i) => _origin + new Vector2(i % _width + 0.5f, i / _width + 0.5f) * _cell;
        bool Free(int i) => !Blocks(Centre(i), radius * 0.9f);
        var seen = new bool[_blocked.Length];
        var queue = new Queue<int>();
        queue.Enqueue(start);
        seen[start] = true;
        while (queue.Count > 0)
        {
            int i = queue.Dequeue();
            if (i == goal)
            {
                return true;
            }
            int x = i % _width, z = i / _width;
            foreach ((int nx, int nz) in new[] { (x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1) })
            {
                if (nx >= 0 && nz >= 0 && nx < _width && nz < _depth)
                {
                    int j = nz * _width + nx;
                    if (!seen[j] && Free(j))
                    {
                        seen[j] = true;
                        queue.Enqueue(j);
                    }
                }
            }
        }
        return false;
    }

    /// <inheritdoc />
    public bool Equals(Walls other)
        => other != null && other._origin == _origin && other._cell == _cell && other._width == _width && other._depth == _depth && other._blocked.SequenceEqual(_blocked) && other._top.SequenceEqual(_top);

    /// <inheritdoc />
    public override bool Equals(object obj) => obj is Walls other && Equals(other);

    /// <inheritdoc />
    public override int GetHashCode() => HashCode.Combine(_origin, _cell, _width, _depth);
}
