using System;
using System.Collections.Generic;
using System.Globalization;
using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// One level of a <see cref="LodInstance" />: ONE instance, or a SET of instances (one canopy surface that gives way to
/// many trees), used out to <see cref="MaxDistance" /> from the camera. Each instance's <see cref="ModelInstance.World" />
/// is its place WITHIN the level-of-detail object: it is drawn at <c>instance.World * lod.World</c>. Everything else of
/// the instance (its pose, animation, tint, alpha, hidden nodes, shadow switches, <see cref="ModelInstance.NeverCull" />)
/// works as for an instance drawn alone.
/// </summary>
public sealed class LodLevel
{
    /// <summary>A level of <paramref name="instances" /> used out to <paramref name="maxDistance" />.</summary>
    /// <param name="instances">The instances of the level, drawn together (none is allowed: a gap in which nothing shows).</param>
    /// <param name="maxDistance">
    /// World units from the camera to the object's position, before the renderer's <see cref="RenderQuality.LodDistanceScale" />;
    /// <see cref="float.PositiveInfinity" /> for the last level means NO CUT-OFF (the object never disappears with distance).
    /// </param>
    public LodLevel(IEnumerable<ModelInstance> instances, float maxDistance)
    {
        Instances = instances == null ? new List<ModelInstance>() : new List<ModelInstance>(instances);
        MaxDistance = maxDistance;
    }

    /// <summary>A level of one instance.</summary>
    /// <param name="instance">The instance.</param>
    /// <param name="maxDistance">The distance out to which the level is used (see <see cref="LodLevel(IEnumerable{ModelInstance}, float)" />).</param>
    public LodLevel(ModelInstance instance, float maxDistance)
        : this(instance == null ? null : new[] { instance }, maxDistance)
    {
    }

    /// <summary>The instances of the level (change them freely; each one's World is its place within the object).</summary>
    public List<ModelInstance> Instances { get; }

    /// <summary>The distance out to which the level is used (infinite: no end). Change it with <see cref="LodInstance.SetMaxDistance" />.</summary>
    public float MaxDistance { get; internal set; }
}

/// <summary>What a <see cref="LodState" /> says about a <see cref="LodInstance" />'s last selection.</summary>
public enum LodStateKind
{
    /// <summary>Never selected yet.</summary>
    NotDrawn,

    /// <summary>Left out by culling (outside the camera's view and every shadow map's volume): no distance was measured, nothing drawn.</summary>
    Culled,

    /// <summary>One level, whole (<see cref="LodState.Level" />).</summary>
    Level,

    /// <summary>
    /// Inside a fade band: <see cref="LodState.Level" /> fades out while <see cref="LodState.NextLevel" /> fades in (both
    /// drawn, with complementary dither patterns), or - <see cref="LodState.NextLevel" /> -1 - the last level fades out
    /// towards its cut-off.
    /// </summary>
    Fading,

    /// <summary>Beyond the last level's maximum distance: nothing drawn.</summary>
    BeyondCutOff,
}

/// <summary>
/// What a <see cref="LodInstance" /> showed at its last selection - read it to advance animation only for the levels
/// that are shown (<see cref="LodInstance.GetShownLevels" />).
/// </summary>
public readonly record struct LodState
{
    // Stored one above the level, so that default(LodState) is NotDrawn with both levels -1.
    private readonly int levelPlusOne;
    private readonly int nextLevelPlusOne;

    private LodState(LodStateKind kind, int level, int nextLevel, float progress)
    {
        Kind = kind;
        levelPlusOne = level + 1;
        nextLevelPlusOne = nextLevel + 1;
        Progress = progress;
    }

    /// <summary>Never selected yet (also <c>default</c>).</summary>
    public static LodState NotDrawn => new LodState(LodStateKind.NotDrawn, -1, -1, 0f);

    /// <summary>Left out by culling.</summary>
    public static LodState Culled => new LodState(LodStateKind.Culled, -1, -1, 0f);

    /// <summary>Beyond the last level's maximum distance.</summary>
    public static LodState BeyondCutOff => new LodState(LodStateKind.BeyondCutOff, -1, -1, 0f);

    /// <summary>What the selection says.</summary>
    public LodStateKind Kind { get; }

    /// <summary>The level shown whole (<see cref="LodStateKind.Level" />), or the nearer level fading out (<see cref="LodStateKind.Fading" />); -1 otherwise.</summary>
    public int Level => levelPlusOne - 1;

    /// <summary>The farther level fading in (<see cref="LodStateKind.Fading" />); -1 at the final cut-off's fade and for every other kind.</summary>
    public int NextLevel => nextLevelPlusOne - 1;

    /// <summary>
    /// How far through the fade, in (0, 1) and in steps of 1/64: <see cref="Level" /> covers <c>1 - Progress</c>,
    /// <see cref="NextLevel" /> covers <c>Progress</c>. 0 unless fading.
    /// </summary>
    public float Progress { get; }

    /// <summary>True inside a fade band.</summary>
    public bool IsFading => Kind == LodStateKind.Fading;

    /// <summary>One level shown whole.</summary>
    /// <param name="level">The level.</param>
    /// <returns>The state.</returns>
    public static LodState Whole(int level) => new LodState(LodStateKind.Level, level, -1, 0f);

    /// <summary>A fade: <paramref name="from" /> going out, <paramref name="to" /> coming in (-1: the final cut-off).</summary>
    /// <param name="from">The nearer level, fading out.</param>
    /// <param name="to">The farther level, fading in, or -1 at the final cut-off.</param>
    /// <param name="progress">How far through the fade, in (0, 1).</param>
    /// <returns>The state.</returns>
    public static LodState Fade(int from, int to, float progress) => new LodState(LodStateKind.Fading, from, to < 0 ? -1 : to, progress);

    /// <summary>The share of a level's pixels that are drawn, 0 when it is not shown.</summary>
    /// <param name="level">The level.</param>
    /// <returns>The coverage, 0 to 1.</returns>
    public float Coverage(int level)
    {
        if (Kind == LodStateKind.Level) return Level == level ? 1f : 0f;
        if (Kind != LodStateKind.Fading) return 0f;
        if (Level == level) return 1f - Progress;
        if (NextLevel >= 0 && NextLevel == level) return Progress;
        return 0f;
    }

    /// <summary>True when <paramref name="level" /> is drawn (wholly or fading).</summary>
    /// <param name="level">The level.</param>
    /// <returns>True when shown.</returns>
    public bool IsShown(int level) => Coverage(level) > 0f;

    /// <summary>The levels drawn, each with its coverage: none, one, or two while fading (nearer first).</summary>
    /// <returns>A new array.</returns>
    public (int Level, float Coverage)[] GetShownLevels() => Kind switch
    {
        LodStateKind.Level => new[] { (Level, 1f) },
        LodStateKind.Fading when NextLevel >= 0 => new[] { (Level, 1f - Progress), (NextLevel, Progress) },
        LodStateKind.Fading => new[] { (Level, 1f - Progress) },
        _ => Array.Empty<(int, float)>(),
    };

    /// <summary>The state in words (<c>Level(1)</c>, <c>Fading(0 -&gt; 1, 0.5)</c>, <c>Culled</c>...).</summary>
    /// <returns>The text.</returns>
    public override string ToString() => Kind switch
    {
        LodStateKind.Level => "Level(" + Level + ")",
        LodStateKind.Fading => "Fading(" + Level + " -> " + (NextLevel >= 0 ? NextLevel.ToString(CultureInfo.InvariantCulture) : "cut-off") + ", " + Progress.ToString(CultureInfo.InvariantCulture) + ")",
        _ => Kind.ToString(),
    };

    /// <summary>The draws of the state: the first level and its dither code, and the second (or -1) and its code (0: whole).</summary>
    internal (int Level, uint Code, int Second, uint SecondCode) Draws()
    {
        if (Kind == LodStateKind.Level) return (Level, 0, -1, 0);
        if (Kind != LodStateKind.Fading) return (-1, 0, -1, 0);
        uint step = (uint)MathF.Round(Progress * LodDither.Steps, MidpointRounding.AwayFromZero);
        return (Level, LodDither.Code(false, step), NextLevel, NextLevel >= 0 ? LodDither.Code(true, step) : 0);
    }
}

/// <summary>
/// A LEVEL-OF-DETAIL OBJECT: several <see cref="LodLevel" />s, most detailed first, sharing ONE position
/// (<see cref="World" />); the native renderer draws only the level the eyes' distance calls for. Construct it as in
/// source A, then register it with <see cref="Scene.Add(LodInstance)"/> (VR): from then on it is in the scene until
/// <see cref="Dispose"/>, and its levels' instances are drawn only through it.
/// </summary>
/// <remarks>
/// <para>
/// How the native side draws it (this build): the FIRST level's first instance stands for the whole - its animation
/// (clips are played by number on whichever level is drawn; the levels of one thing have the same clips), look,
/// visibility and node visibility; the levels' instances are drawn at <see cref="World"/> (their own
/// <see cref="ModelInstance.World"/> is not composed in). The switch is HARD with a hysteresis band of
/// <see cref="Hysteresis"/> times the first switch distance (in metres) around each switch distance - the forest game's
/// LOD pair - and, with a <see cref="FadeBand"/> above 0, a DITHERED CROSS-FADE inside the band (source A's pattern: the
/// nearer level fades out while the farther fades in, with complementary dither patterns, in steps of 1/64; the last
/// level fades out towards its cut-off). <see cref="NeverCull"/> keeps it out of culling. Distances are measured from
/// the point between the eyes and scaled by <see cref="RenderQuality.LodDistanceScale"/>. Give the levels' instances
/// their clips in the same <see cref="VrSession.Batch"/> as <c>Scene.Add</c> (or after it).
/// </para>
/// <para>
/// <see cref="State"/> and <see cref="GetShownLevels"/> report the native selection of the last published frame while
/// the object is in a scene (before its first frame, and outside a scene, the last <see cref="Select"/> made in C#, pure
/// maths).
/// </para>
/// </remarks>
public sealed class LodInstance : IDisposable
{
    /// <summary>The default fade band: the last tenth of each level's range.</summary>
    public const float DefaultFadeBand = 0.1f;

    /// <summary>The default hysteresis: 2 % of the distance.</summary>
    public const float DefaultHysteresis = 0.02f;

    private readonly List<LodLevel> levels;
    private LodChoice choice = LodChoice.Initial;
    private VrSession session;
    private ulong handle;
    private Matrix4x4 world;
    private float fadeBand = DefaultFadeBand;
    private float hysteresis = DefaultHysteresis;
    private bool neverCull;

    /// <summary>An object at <paramref name="world" /> with <paramref name="levels" />, most detailed first.</summary>
    /// <param name="world">The object's place.</param>
    /// <param name="levels">The levels, most detailed first.</param>
    /// <exception cref="ArgumentException">
    /// There is no level, a maximum distance is not above 0 (or is NaN), the distances do not grow from level to level, or
    /// a level before the last has no end (infinite distance).
    /// </exception>
    public LodInstance(Matrix4x4 world, IEnumerable<LodLevel> levels)
    {
        ArgumentNullException.ThrowIfNull(levels);
        this.levels = new List<LodLevel>(levels);
        float[] distances = new float[this.levels.Count];
        for (int index = 0; index < distances.Length; index++)
        {
            if (this.levels[index] == null) throw new ArgumentException("Level " + index + " of a LodInstance is null.", nameof(levels));
            distances[index] = this.levels[index].MaxDistance;
        }

        CheckDistances(distances, nameof(levels));
        this.world = world;
    }

    /// <summary>The object's place: every level's instances are drawn at <c>instance.World * World</c>, and its translation is the position distances are measured to.</summary>
    public Matrix4x4 World
    {
        get => world;
        set
        {
            world = value;
            Update();
        }
    }

    /// <summary>The fade band as a fraction of each switching distance, 0 to 1 (0: hard cuts; a dithered cross-fade inside it). Default <see cref="DefaultFadeBand" />.</summary>
    public float FadeBand
    {
        get => fadeBand;
        set
        {
            fadeBand = value;
            Update();
        }
    }

    /// <summary>The slack of the distance the choice follows, as a fraction of the distance, 0 to 0.5 (natively: that fraction of the first switch distance, in metres). Default <see cref="DefaultHysteresis" />.</summary>
    public float Hysteresis
    {
        get => hysteresis;
        set
        {
            hysteresis = value;
            Update();
        }
    }

    /// <summary>True to keep the object even when its bounds are outside every view (a command). Default false.</summary>
    public bool NeverCull
    {
        get => neverCull;
        set
        {
            neverCull = value;
            Update();
        }
    }

    /// <summary>The native handle once added to a scene (0 before).</summary>
    public ulong Handle => handle;

    /// <summary>True once added to a scene and not disposed.</summary>
    public bool IsInScene => handle != 0;

    /// <summary>Removes it from the scene (a command; its levels' instances stay, not drawn, until you dispose them). Safe to call twice.</summary>
    public void Dispose()
    {
        if (handle == 0 || session == null || session.IsClosed)
        {
            handle = 0;
            return;
        }

        ulong h = handle;
        handle = 0;
        try
        {
            NativeCall.Check(NativeMethods.cbhmd_destroy(session.Native, h), "Removing a level-of-detail instance");
        }
        catch (ObjectDisposedException)
        {
        }
        catch (VrException ex) when (ex.Status is VrStatus.WrongState or VrStatus.InvalidHandle)
        {
        }
    }

    /// <summary>The metres of the native hysteresis band.</summary>
    private float HysteresisMetres => float.IsFinite(levels[0].MaxDistance) ? Math.Clamp(hysteresis, 0f, 0.5f) * levels[0].MaxDistance : 0f;

    /// <summary>Makes the native level-of-detail instance (<see cref="Scene.Add(LodInstance)"/>).</summary>
    internal unsafe void AddTo(VrSession owner)
    {
        if (handle != 0)
        {
            throw new InvalidOperationException("The LodInstance is in a scene already.");
        }

        List<ulong> instances = new List<ulong>();
        uint[] counts = new uint[levels.Count];
        float[] distances = new float[levels.Count];
        for (int l = 0; l < levels.Count; l++)
        {
            foreach (ModelInstance i in levels[l].Instances)
            {
                if (i.Session != owner)
                {
                    throw new ArgumentException("A level's instance belongs to another session.");
                }

                instances.Add(i.Handle);
            }

            counts[l] = (uint)levels[l].Instances.Count;
            distances[l] = levels[l].MaxDistance;
        }

        ulong[] all = instances.ToArray();
        fixed (ulong* pi = all)
        fixed (uint* pc = counts)
        fixed (float* pd = distances)
        {
            NativeCall.Check(NativeMethods.cbhmd_lod_create(owner.Native, NMat4.From(world), pi, pc, pd, (uint)levels.Count, fadeBand, HysteresisMetres, Interop.Native.Flag(neverCull), out handle), "Adding a level-of-detail instance");
        }

        session = owner;
    }

    private unsafe void Update()
    {
        if (handle == 0 || session == null)
        {
            return;
        }

        float[] distances = new float[levels.Count];
        for (int l = 0; l < distances.Length; l++)
        {
            distances[l] = levels[l].MaxDistance;
        }

        fixed (float* pd = distances)
        {
            NativeCall.Check(NativeMethods.cbhmd_lod_update(session.Native, handle, NMat4.From(world), pd, (uint)distances.Length, fadeBand, HysteresisMetres, Interop.Native.Flag(neverCull)), "Changing a level-of-detail instance");
        }
    }

    /// <summary>The levels, most detailed first.</summary>
    public IReadOnlyList<LodLevel> Levels => levels;

    /// <summary>
    /// What the last selection showed: while the object is in a scene, the native selection of the last published frame
    /// (a fade's <see cref="LodState.Progress"/> in steps of 1/64); before its first frame, and outside a scene, the last
    /// <see cref="Select"/> made in C#.
    /// </summary>
    public LodState State => ReadPublishedState() ?? choice.State;

    /// <summary>The frame <see cref="State"/> was published in (0 before the first, or outside a scene).</summary>
    public ulong StateFrame { get; private set; }

    private unsafe LodState? ReadPublishedState()
    {
        if (handle == 0 || session == null || session.IsClosed)
        {
            return null;
        }

        NLodState n;
        ulong frame;
        int status = NativeMethods.cbhmd_lod_state_read(session.Native, handle, &n, &frame);
        if (status == (int)VrStatus.NotFound || status == (int)VrStatus.WrongState)
        {
            return null;
        }

        NativeCall.Check(status, "Reading a level-of-detail state");
        StateFrame = frame;
        return n.Kind switch
        {
            1 => LodState.Culled,
            2 => LodState.BeyondCutOff,
            3 => LodState.Whole(n.Level),
            4 => LodState.Fade(n.Level, n.NextLevel, n.Progress),
            _ => frame == 0 ? null : LodState.NotDrawn,
        };
    }

    /// <summary>The position distances are measured to: the translation of <see cref="World" />.</summary>
    public Vector3 Position => World.Translation;

    /// <summary>
    /// The bounds of every level's instances (their models' culling bounds placed by their World) in the object's space,
    /// or null when no level has an instance. Worked out on every read (instances and their places may change any time).
    /// </summary>
    public (Vector3 Min, Vector3 Max)? Bounds
    {
        get
        {
            bool any = false;
            Vector3 low = default;
            Vector3 high = default;
            foreach (LodLevel level in levels)
            {
                foreach (ModelInstance instance in level.Instances)
                {
                    if (instance == null) continue;
                    UnionBox(instance.Model.CullingBoundsMin, instance.Model.CullingBoundsMax, instance.World, ref any, ref low, ref high);
                }
            }

            return any ? (low, high) : null;
        }
    }

    /// <summary>Sets a level's maximum distance.</summary>
    /// <param name="level">The level.</param>
    /// <param name="maxDistance">The new distance.</param>
    /// <exception cref="ArgumentOutOfRangeException">There is no such level.</exception>
    /// <exception cref="ArgumentException">The distances would no longer grow, or a level before the last would have no end (nothing changes).</exception>
    public void SetMaxDistance(int level, float maxDistance)
    {
        if (level < 0 || level >= levels.Count) throw new ArgumentOutOfRangeException(nameof(level), "LodInstance.SetMaxDistance: there is no level " + level + " (the object has " + levels.Count + " levels).");
        float[] distances = new float[levels.Count];
        for (int index = 0; index < distances.Length; index++) distances[index] = levels[index].MaxDistance;
        distances[level] = maxDistance;
        CheckDistances(distances, nameof(maxDistance));
        levels[level].MaxDistance = maxDistance;
        Update();
    }

    /// <summary>
    /// The levels shown at the last selection, to advance their animation (and only theirs):
    /// <c>foreach (LodLevel level in lod.GetShownLevels()) AnimationPlayer.UpdateAll(level.Instances, ...)</c>.
    /// </summary>
    /// <returns>The shown levels, nearer first.</returns>
    public IEnumerable<LodLevel> GetShownLevels()
    {
        LodState state = State;
        for (int index = 0; index < levels.Count; index++)
        {
            if (state.IsShown(index)) yield return levels[index];
        }
    }

    /// <summary>
    /// Chooses the levels for a camera at <paramref name="cameraPosition" /> with every distance times
    /// <paramref name="distanceScale" /> (the renderer's quality scale; 1 for the distances as given), WITHOUT culling,
    /// and returns the state (kept, as <see cref="State" />). The renderer calls it; call it yourself to choose before a
    /// frame, outside a renderer.
    /// </summary>
    /// <param name="cameraPosition">The camera's position.</param>
    /// <param name="distanceScale">The distance scale (a value that is not a positive number counts as 1).</param>
    /// <returns>The state.</returns>
    public LodState Select(Vector3 cameraPosition, float distanceScale = 1f)
    {
        Span<float> distances = levels.Count <= 16 ? stackalloc float[levels.Count] : new float[levels.Count];
        for (int index = 0; index < distances.Length; index++) distances[index] = levels[index].MaxDistance;
        return choice.Select(distances, Vector3.Distance(cameraPosition, Position), FadeBand, Hysteresis, distanceScale);
    }

    /// <summary>Records that culling left the object out (no distance measured).</summary>
    internal void MarkCulled() => choice.State = LodState.Culled;

    /// <summary>
    /// The distance the choice uses: the camera's distance, or - after an earlier selection - the earlier followed distance
    /// moved only as far as needed to stay within <paramref name="hysteresis" /> (a fraction, clamped to 0..0.5) of the
    /// camera's distance.
    /// </summary>
    /// <param name="previous">The distance followed before, or null.</param>
    /// <param name="distance">The camera's distance.</param>
    /// <param name="hysteresis">The slack.</param>
    /// <returns>The followed distance.</returns>
    internal static float FollowDistance(float? previous, float distance, float hysteresis)
    {
        float slack = float.IsFinite(hysteresis) ? Math.Clamp(hysteresis, 0f, 0.5f) : 0f;
        if (previous.HasValue && float.IsFinite(previous.Value) && float.IsFinite(distance)) return Math.Clamp(previous.Value, distance * (1f - slack), distance * (1f + slack));
        return distance;
    }

    /// <summary>
    /// The levels for <paramref name="distance" /> (already followed): levels with maximum distances
    /// <paramref name="maxDistances" /> (each times <paramref name="scale" />; a scale that is not a positive number counts
    /// as 1), and a fade band of <paramref name="fadeBand" /> (0..1) of each switching distance, never reaching back past
    /// the level before. Progress is rounded to the dither's steps.
    /// </summary>
    /// <param name="maxDistances">The levels' maximum distances.</param>
    /// <param name="fadeBand">The fade band.</param>
    /// <param name="scale">The distance scale.</param>
    /// <param name="distance">The distance.</param>
    /// <returns>The state.</returns>
    internal static LodState ChooseLevels(ReadOnlySpan<float> maxDistances, float fadeBand, float scale, float distance)
    {
        float band = float.IsFinite(fadeBand) ? Math.Clamp(fadeBand, 0f, 1f) : 0f;
        if (!(float.IsFinite(scale) && scale > 0f)) scale = 1f;
        float previousEnd = 0f;
        for (int level = 0; level < maxDistances.Length; level++)
        {
            float end = maxDistances[level] * scale;
            if (distance < end)
            {
                if (band == 0f || float.IsInfinity(end)) return LodState.Whole(level);
                float start = MathF.Max(end * (1f - band), previousEnd);
                if (distance < start || end <= start) return LodState.Whole(level);
                uint step = (uint)MathF.Round((distance - start) / (end - start) * LodDither.Steps, MidpointRounding.AwayFromZero);
                int to = level + 1 < maxDistances.Length ? level + 1 : -1;
                if (step == 0) return LodState.Whole(level);
                if (step >= LodDither.Steps) return to >= 0 ? LodState.Whole(to) : LodState.BeyondCutOff;
                return LodState.Fade(level, to, step / (float)LodDither.Steps);
            }

            previousEnd = end;
        }

        return LodState.BeyondCutOff;
    }

    /// <summary>The axis-aligned union of boxes each placed by a matrix; null for none (an empty box, min above max, is skipped).</summary>
    /// <param name="boxes">The boxes and their matrices.</param>
    /// <returns>The union, or null.</returns>
    internal static (Vector3 Min, Vector3 Max)? UnionBounds(IEnumerable<(Vector3 Min, Vector3 Max, Matrix4x4 World)> boxes)
    {
        bool any = false;
        Vector3 low = default;
        Vector3 high = default;
        foreach ((Vector3 min, Vector3 max, Matrix4x4 world) in boxes) UnionBox(min, max, world, ref any, ref low, ref high);
        return any ? (low, high) : null;
    }

    private static void UnionBox(Vector3 min, Vector3 max, in Matrix4x4 world, ref bool any, ref Vector3 low, ref Vector3 high)
    {
        if (!(min.X <= max.X && min.Y <= max.Y && min.Z <= max.Z)) return;
        for (int corner = 0; corner < 8; corner++)
        {
            Vector3 local = new Vector3((corner & 1) == 0 ? min.X : max.X, (corner & 2) == 0 ? min.Y : max.Y, (corner & 4) == 0 ? min.Z : max.Z);
            Vector3 point = Vector3.Transform(local, world);
            if (any)
            {
                low = Vector3.Min(low, point);
                high = Vector3.Max(high, point);
            }
            else
            {
                low = point;
                high = point;
                any = true;
            }
        }
    }

    /// <summary>The error for maximum distances that cannot be levels.</summary>
    private static void CheckDistances(ReadOnlySpan<float> distances, string parameter)
    {
        if (distances.Length == 0) throw new ArgumentException("A LodInstance needs at least one level; give it its levels, most detailed first.", parameter);
        float previous = 0f;
        for (int level = 0; level < distances.Length; level++)
        {
            float distance = distances[level];
            if (float.IsNaN(distance) || distance <= previous)
            {
                throw new ArgumentException("Level " + level + " of a LodInstance has the maximum distance " + distance.ToString(CultureInfo.InvariantCulture) + ": each level's distance must be above 0 and above the level before's (" + previous.ToString(CultureInfo.InvariantCulture) + ").", parameter);
            }

            if (float.IsInfinity(distance) && level + 1 < distances.Length)
            {
                throw new ArgumentException("Level " + level + " of a LodInstance has no end (infinite distance), but more levels follow it; only the last level may have no end.", parameter);
            }

            previous = distance;
        }
    }
}

/// <summary>The state of the choice that persists between frames: the distance followed (hysteresis) and the last state.</summary>
internal struct LodChoice
{
    /// <summary>The distance followed, or null before the first selection.</summary>
    public float? Followed;

    /// <summary>The last state.</summary>
    public LodState State;

    /// <summary>A choice that has never selected.</summary>
    public static LodChoice Initial => new LodChoice { Followed = null, State = LodState.NotDrawn };

    /// <summary>One selection at camera distance <paramref name="distance" />: follows it with the hysteresis' slack, then chooses; keeps and returns the state.</summary>
    /// <param name="maxDistances">The levels' maximum distances.</param>
    /// <param name="distance">The camera's distance.</param>
    /// <param name="fadeBand">The fade band.</param>
    /// <param name="hysteresis">The hysteresis.</param>
    /// <param name="scale">The distance scale.</param>
    /// <returns>The state.</returns>
    public LodState Select(ReadOnlySpan<float> maxDistances, float distance, float fadeBand, float hysteresis, float scale)
    {
        float followed = LodInstance.FollowDistance(Followed, distance, hysteresis);
        Followed = followed;
        State = LodInstance.ChooseLevels(maxDistances, fadeBand, scale, followed);
        return State;
    }
}
