using System.Numerics;
using ForestGame.Rules.Sim;

namespace ForestGame.Rules.Present;

/// <summary>What a thing is.</summary>
/// <param name="IsAvian">True for the Avian, false for an animal.</param>
/// <param name="Species">The animal's species (animals only).</param>
public readonly record struct ThingKind(bool IsAvian, Species Species)
{
    /// <summary>An animal of a species.</summary>
    /// <param name="species">The species.</param>
    /// <returns>The kind.</returns>
    public static ThingKind Animal(Species species) => new ThingKind(false, species);

    /// <summary>The Avian.</summary>
    public static ThingKind Avian => new ThingKind(true, default);
}

/// <summary>Where a thing is: standing on (or above) <see cref="Position"/>, facing <see cref="Heading"/>.</summary>
/// <param name="Position">Its feet (the Avian: Her body's centre), world.</param>
/// <param name="Heading">Heading, radians (positive left, 0 = north, -Z).</param>
public readonly record struct Placement(Vector3 Position, float Heading);

/// <summary>How a thing moves.</summary>
public enum AnimationKind
{
    /// <summary>Standing still, breathing.</summary>
    Idle,
    /// <summary>Walking; the phase runs 0 to 1 through a step cycle.</summary>
    Walk,
    /// <summary>A hop; the phase runs 0 to 1.</summary>
    Hop,
    /// <summary>Turning in place.</summary>
    Turn,
    /// <summary>Held in the player's hands.</summary>
    Held,
    /// <summary>Flying: wing-beat phase (0 to 1, 0 wings up) and amplitude (0 gliding, 1 full).</summary>
    Fly,
}

/// <summary>How a thing moves, with its phase.</summary>
/// <param name="Kind">The movement.</param>
/// <param name="Phase">Walk, Hop, Fly: the phase, 0 to 1.</param>
/// <param name="Amplitude">Fly: the wing-beat amplitude, 0 to 1.</param>
public readonly record struct Animation(AnimationKind Kind, float Phase, float Amplitude)
{
    /// <summary>Standing still.</summary>
    public static Animation Idle => new Animation(AnimationKind.Idle, 0f, 0f);

    /// <summary>Turning in place.</summary>
    public static Animation Turn => new Animation(AnimationKind.Turn, 0f, 0f);

    /// <summary>Held in the hands.</summary>
    public static Animation Held => new Animation(AnimationKind.Held, 0f, 0f);

    /// <summary>Walking at <paramref name="phase"/>.</summary>
    /// <param name="phase">Step-cycle phase.</param>
    /// <returns>The animation.</returns>
    public static Animation Walk(float phase) => new Animation(AnimationKind.Walk, phase, 0f);

    /// <summary>Hopping at <paramref name="phase"/>.</summary>
    /// <param name="phase">Hop phase.</param>
    /// <returns>The animation.</returns>
    public static Animation Hop(float phase) => new Animation(AnimationKind.Hop, phase, 0f);

    /// <summary>Flying.</summary>
    /// <param name="phase">Wing-beat phase.</param>
    /// <param name="amplitude">Wing-beat amplitude.</param>
    /// <returns>The animation.</returns>
    public static Animation Fly(float phase, float amplitude) => new Animation(AnimationKind.Fly, phase, amplitude);
}

/// <summary>How a thing is marked.</summary>
public enum Highlight
{
    /// <summary>Not marked.</summary>
    None,
    /// <summary>Within reach: lean down (yellow).</summary>
    InReach,
    /// <summary>Ready: pull both triggers (green).</summary>
    Ready,
}

/// <summary>A level to load.</summary>
/// <param name="Forest">The forest (when not a temple).</param>
/// <param name="Temple">The temple (when <paramref name="Forest"/> is null).</param>
public readonly record struct Level(Forest Forest, Temple Temple)
{
    /// <summary>Whether this is a temple's grounds.</summary>
    public bool IsTemple => Forest == null;

    /// <summary>The forest (its trees, logs, boulders, stumps, ferns, ground).</summary>
    /// <param name="forest">The forest.</param>
    /// <returns>The level.</returns>
    public static Level OfForest(Forest forest) => new Level(forest, default);

    /// <summary>A temple's grounds.</summary>
    /// <param name="temple">The temple.</param>
    /// <returns>The level.</returns>
    public static Level OfTemple(Temple temple) => new Level(null, temple);
}

/// <summary>Sky, ground, fog and a full-view fade.</summary>
public struct SceneEnvironment
{
    /// <summary>Sky colour straight up (linear RGB).</summary>
    public Vector3 SkyZenith;
    /// <summary>Sky colour at the horizon.</summary>
    public Vector3 SkyHorizon;
    /// <summary>First ground colour (in patches with <see cref="Ground2"/>).</summary>
    public Vector3 Ground1;
    /// <summary>Second ground colour.</summary>
    public Vector3 Ground2;
    /// <summary>Size of the ground's patches, metres.</summary>
    public float GroundScale;
    /// <summary>Fog colour.</summary>
    public Vector3 FogColour;
    /// <summary>Fog starts at this distance, metres.</summary>
    public float FogStart;
    /// <summary>Fog is at its strongest from this distance, metres.</summary>
    public float FogEnd;
    /// <summary>Strongest fog, 0 to 1.</summary>
    public float FogMax;
    /// <summary>A colour mixed over the whole view (rgb, amount 0 to 1), for fades.</summary>
    public Vector4 Overlay;

    /// <summary>The temples' main and second colours (as the Rust game's placeholder halls).</summary>
    /// <param name="t">The temple.</param>
    /// <returns>(main, second) colours.</returns>
    public static (Vector3 Main, Vector3 Second) TempleColours(Temple t) => t switch
    {
        Temple.T05 => (new Vector3(0.58f, 0.42f, 0.82f), new Vector3(0.55f, 0.7f, 0.95f)),
        Temple.T06 => (new Vector3(0.92f, 0.5f, 0.2f), new Vector3(0.35f, 0.18f, 0.12f)),
        Temple.T07 => (new Vector3(0.35f, 0.82f, 0.75f), new Vector3(0.92f, 0.92f, 0.97f)),
        _ => (new Vector3(0.95f, 0.78f, 0.28f), new Vector3(0.88f, 0.22f, 0.1f)),
    };

    /// <summary>The environment of a level (the Rust game's <c>environment_for</c>).</summary>
    /// <param name="level">The level.</param>
    /// <returns>Its sky, ground and fog, no fade.</returns>
    public static SceneEnvironment For(Level level)
    {
        if (!level.IsTemple)
        {
            return new SceneEnvironment
            {
                SkyZenith = new Vector3(0.32f, 0.48f, 0.72f),
                SkyHorizon = new Vector3(0.74f, 0.8f, 0.78f),
                Ground1 = new Vector3(0.2f, 0.27f, 0.11f),
                Ground2 = new Vector3(0.3f, 0.24f, 0.14f),
                GroundScale = 3f,
                FogColour = new Vector3(0.6f, 0.68f, 0.66f),
                FogStart = 14f,
                FogEnd = 80f,
                FogMax = 0.88f,
                Overlay = Vector4.Zero,
            };
        }
        Vector3 main = TempleColours(level.Temple).Main;
        return new SceneEnvironment
        {
            SkyZenith = new Vector3(0.18f, 0.2f, 0.42f),
            SkyHorizon = new Vector3(0.95f, 0.75f, 0.62f),
            Ground1 = new Vector3(0.42f, 0.45f, 0.32f),
            Ground2 = new Vector3(0.5f, 0.48f, 0.4f),
            GroundScale = 4f,
            FogColour = new Vector3(0.68f * 0.8f + main.X * 0.2f, 0.6f * 0.8f + main.Y * 0.2f, 0.56f * 0.8f + main.Z * 0.2f),
            FogStart = 30f,
            FogEnd = 160f,
            FogMax = 0.7f,
            Overlay = Vector4.Zero,
        };
    }
}

/// <summary>A sound source's voice.</summary>
/// <param name="IsWings">True for the Avian's wings, false for an animal.</param>
/// <param name="Species">The animal's species (animals only).</param>
public readonly record struct Voice(bool IsWings, Species Species)
{
    /// <summary>An animal of a species.</summary>
    /// <param name="species">The species.</param>
    /// <returns>The voice.</returns>
    public static Voice Animal(Species species) => new Voice(false, species);

    /// <summary>The Avian's wings.</summary>
    public static Voice Wings => new Voice(true, default);
}

/// <summary>A one-shot sound.</summary>
public enum CueKind
{
    /// <summary>An animal came within reach.</summary>
    InReach,
    /// <summary>An animal was picked up.</summary>
    PickUp,
    /// <summary>An animal was set down.</summary>
    SetDown,
    /// <summary>The Avian arrived in front of the player.</summary>
    AvianArrives,
    /// <summary>The Avian took the animal.</summary>
    HandOver,
    /// <summary>Points scored (see <see cref="Cue.Points"/>).</summary>
    Points,
    /// <summary>The volume was changed (a short sound at the new level).</summary>
    Volume,
    /// <summary>The game is won.</summary>
    Win,
    /// <summary>The transport to the temple.</summary>
    Transport,
    /// <summary>The menu opened.</summary>
    MenuOpen,
    /// <summary>The menu's highlight moved.</summary>
    MenuMove,
    /// <summary>The menu closed.</summary>
    MenuClose,
    /// <summary>A new game.</summary>
    Restart,
    /// <summary>A menu tap was refused: a short low tone, lower than the menu's closing tone.</summary>
    Refused,
    /// <summary>HOLD TO STRAIGHTEN set a controller's heading: a short soft high tone.</summary>
    Straightened,
}

/// <summary>A one-shot sound, with the points for <see cref="CueKind.Points"/>.</summary>
/// <param name="Kind">Which cue.</param>
/// <param name="Points">Points scored (Points only).</param>
public readonly record struct Cue(CueKind Kind, uint Points = 0)
{
    /// <summary>Implicitly a cue without points.</summary>
    /// <param name="kind">The cue.</param>
    public static implicit operator Cue(CueKind kind) => new Cue(kind);
}

/// <summary>A background sound.</summary>
/// <param name="IsTemple">True for a temple's grounds, false for the forest.</param>
/// <param name="Temple">Which temple.</param>
public readonly record struct Ambience(bool IsTemple, Temple Temple)
{
    /// <summary>The forest (wind in the trees, distant birds).</summary>
    public static Ambience Forest => new Ambience(false, default);

    /// <summary>A temple's grounds.</summary>
    /// <param name="temple">The temple.</param>
    /// <returns>The ambience.</returns>
    public static Ambience OfTemple(Temple temple) => new Ambience(true, temple);
}
