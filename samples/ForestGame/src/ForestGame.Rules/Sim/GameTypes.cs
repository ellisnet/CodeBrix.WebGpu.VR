using System.Numerics;

namespace ForestGame.Rules.Sim;

/// <summary>Where the game is.</summary>
public enum PhaseKind
{
    /// <summary>In the forest, finding animals.</summary>
    Forest,
    /// <summary>Being carried to a temple (a fade out and in).</summary>
    Transport,
    /// <summary>At the temple: the game is won; wander and look.</summary>
    Temple,
}

/// <summary>Where the game is, with the phase's own values.</summary>
/// <param name="Kind">The phase.</param>
/// <param name="T">Transport: seconds into it. Temple: seconds since arriving.</param>
/// <param name="Temple">Transport: where to. Temple: which temple.</param>
public readonly record struct Phase(PhaseKind Kind, float T, Temple Temple)
{
    /// <summary>In the forest.</summary>
    public static Phase Forest => new Phase(PhaseKind.Forest, 0f, default);

    /// <summary>Being carried to <paramref name="temple"/>, <paramref name="t"/> seconds in.</summary>
    /// <param name="t">Seconds into the transport.</param>
    /// <param name="temple">Where to.</param>
    /// <returns>The phase.</returns>
    public static Phase Transport(float t, Temple temple) => new Phase(PhaseKind.Transport, t, temple);

    /// <summary>At <paramref name="temple"/>, <paramref name="since"/> seconds after arriving.</summary>
    /// <param name="temple">Which temple.</param>
    /// <param name="since">Seconds since arriving.</param>
    /// <returns>The phase.</returns>
    public static Phase AtTemple(Temple temple, float since) => new Phase(PhaseKind.Temple, since, temple);
}

/// <summary>
/// An entry of the in-game menu. The VR library draws and runs the menu (the hold-MENU ring, the
/// highlight, pointing, the trigger); the game supplies the entries in this order and is told which
/// was chosen (<see cref="Game.ChooseMenuItem"/>).
/// </summary>
public enum MenuItem
{
    /// <summary>Close the menu and go on (a library built-in).</summary>
    Resume,
    /// <summary>Park both controllers again and align each anew by its menu tap (a library built-in; the game waits until both are active again).</summary>
    Realign,
    /// <summary>Recentre: straight ahead is where the head looks, the eye height re-calibrated, the altitude kept (a library built-in).</summary>
    Recentre,
    /// <summary>A new forest, score 0 (the game's own entry).</summary>
    Restart,
    /// <summary>End the game (the game's own entry).</summary>
    Quit,
}

/// <summary>The menu entries' order and words.</summary>
public static class MenuItems
{
    /// <summary>The entries, top to bottom.</summary>
    public static readonly MenuItem[] All = { MenuItem.Resume, MenuItem.Realign, MenuItem.Recentre, MenuItem.Restart, MenuItem.Quit };

    /// <summary>The menu's title.</summary>
    public const string Title = "GAME MENU";

    /// <summary>The word shown.</summary>
    /// <param name="item">The entry.</param>
    /// <returns>Its label.</returns>
    public static string Label(this MenuItem item) => item switch
    {
        MenuItem.Resume => "RESUME",
        MenuItem.Realign => "REALIGN",
        MenuItem.Recentre => "RECENTRE",
        MenuItem.Restart => "RESTART",
        _ => "QUIT",
    };
}

/// <summary>What the application tells the game each frame.</summary>
public struct FrameIn
{
    /// <summary>Seconds since the last frame.</summary>
    public float Dt;
    /// <summary>The player (head, hands, triggers), world.</summary>
    public Player Player;
    /// <summary>
    /// The application holds the game (nothing moves, no locomotion) while the menu stays usable:
    /// the controllers are being aligned again after a REALIGN (the VR library's
    /// <c>FrameInput.Realigning</c>).
    /// </summary>
    public bool OnHold;
}

/// <summary>Something that happened, for the presentation (sounds, prompts) and the log.</summary>
public abstract record GameEvent
{
    /// <summary>An animal called.</summary>
    /// <param name="Id">Its id.</param>
    /// <param name="Species">Its species.</param>
    /// <param name="Position">Where it is.</param>
    public sealed record Call(uint Id, Species Species, Vector3 Position) : GameEvent;

    /// <summary>An animal came within reach (highlighted).</summary>
    /// <param name="Id">Its id.</param>
    public sealed record InReach(uint Id) : GameEvent;

    /// <summary>The player picked up an animal.</summary>
    /// <param name="Id">Its id.</param>
    /// <param name="Species">Its species.</param>
    public sealed record PickedUp(uint Id, Species Species) : GameEvent;

    /// <summary>The player set an animal down.</summary>
    /// <param name="Id">Its id.</param>
    public sealed record SetDown(uint Id) : GameEvent;

    /// <summary>The Avian started coming down.</summary>
    public sealed record AvianComing : GameEvent;

    /// <summary>The Avian is hovering in front of the player.</summary>
    public sealed record AvianArrived : GameEvent;

    /// <summary>The Avian took the animal: points scored.</summary>
    /// <param name="Id">Its id.</param>
    /// <param name="Species">Its species.</param>
    /// <param name="Points">Points for it.</param>
    /// <param name="Score">The score now.</param>
    public sealed record HandedOver(uint Id, Species Species, uint Points, uint Score) : GameEvent;

    /// <summary>The Avian is out of sight with the animal.</summary>
    public sealed record AvianAway : GameEvent;

    /// <summary>The Avian is back in Her flight.</summary>
    public sealed record AvianBack : GameEvent;

    /// <summary>100 points: the game is won; the transport starts soon.</summary>
    /// <param name="Score">The final score.</param>
    public sealed record Won(uint Score) : GameEvent;

    /// <summary>The transport to a temple started.</summary>
    /// <param name="Temple">Where to.</param>
    public sealed record TransportStarted(Temple Temple) : GameEvent;

    /// <summary>Arrived at the temple.</summary>
    /// <param name="Temple">Which.</param>
    public sealed record TempleArrived(Temple Temple) : GameEvent;

    /// <summary>The menu opened (the game pauses until it closes).</summary>
    public sealed record MenuOpened : GameEvent;

    /// <summary>The menu's highlight moved.</summary>
    /// <param name="Selected">The entry highlighted now.</param>
    public sealed record MenuMoved(MenuItem Selected) : GameEvent;

    /// <summary>The menu closed (the game goes on).</summary>
    public sealed record MenuClosed : GameEvent;

    /// <summary>A new game began.</summary>
    /// <param name="Seed">The new forest's seed.</param>
    public sealed record Restarted(ulong Seed) : GameEvent;

    /// <summary>The player chose QUIT.</summary>
    public sealed record Quit : GameEvent;

    /// <summary>The player chose RECENTRE (the menu closes; the VR library recentres).</summary>
    public sealed record RecentreRequested : GameEvent;

    /// <summary>
    /// The player chose REALIGN (the menu closes; the VR library parks the controllers and the
    /// application holds the game until both are aligned again: <see cref="FrameIn.OnHold"/>).
    /// </summary>
    public sealed record RealignRequested : GameEvent;

    /// <summary>The player's flight: took off, a drop started, landed (on the ground or on a top), reached the ceiling.</summary>
    /// <param name="What">What happened.</param>
    /// <param name="Altitude">The altitude then, metres above the ground.</param>
    public sealed record Flew(FlightEvent What, float Altitude) : GameEvent;

    /// <summary>
    /// The player must be put at <paramref name="Position"/> (y ignored) looking towards
    /// <paramref name="Heading"/> (radians), ON THE GROUND (the altitude goes to 0): at the start, after a restart,
    /// on arriving at a temple.
    /// </summary>
    /// <param name="Position">Where (x, z).</param>
    /// <param name="Heading">Heading.</param>
    public sealed record Teleport(Vector3 Position, float Heading) : GameEvent;
}

/// <summary>The held animal.</summary>
/// <param name="Id">Its id.</param>
/// <param name="ReleasedFor">Seconds a trigger has been released.</param>
public readonly record struct Held(uint Id, float ReleasedFor);

/// <summary>How to start a game.</summary>
/// <param name="Seed">The forest's seed.</param>
/// <param name="StartScore">Starting score (for testing the end quickly).</param>
/// <param name="Temple">The temple to go to on winning (null: chosen at random).</param>
/// <param name="Rules">The rules' thresholds.</param>
public readonly record struct GameOptions(ulong Seed, uint StartScore, Temple? Temple, GameRules Rules);

/// <summary>Counters over a game.</summary>
public struct Stats
{
    /// <summary>Animals picked up.</summary>
    public uint PickedUp;
    /// <summary>Animals handed over.</summary>
    public uint HandedOver;
    /// <summary>Animals set down again.</summary>
    public uint SetDown;
    /// <summary>Restarts.</summary>
    public uint Restarts;
    /// <summary>Seconds played (not paused).</summary>
    public float Played;
}
