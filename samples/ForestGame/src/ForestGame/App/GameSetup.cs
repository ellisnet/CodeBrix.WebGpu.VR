using ForestGame.Rules.Settings;
using ForestGame.Rules.Sim;

namespace ForestGame.App;

/// <summary>How the game is set up (the Rust game's <c>Setup</c>).</summary>
public sealed record GameSetup
{
    /// <summary>The forest's seed.</summary>
    public ulong Seed { get; init; } = 1;

    /// <summary>Starting score (0 to 99).</summary>
    public uint StartScore { get; init; }

    /// <summary>The temple to go to (null: at random).</summary>
    public Temple? Temple { get; init; }

    /// <summary>Comfort settings (the settings file and the command line).</summary>
    public GameSettings Settings { get; init; } = new GameSettings();

    /// <summary>Print what happens (pick-ups, hand-overs, ...) to the log.</summary>
    public bool Verbose { get; init; } = true;

    /// <summary>Where to keep the volume when the volume buttons change it (null: not kept).</summary>
    public string SettingsFile { get; init; }

    /// <summary>A diagnostic: the game is won this many seconds after it starts (null: never by itself;
    /// <c>--diagnostic-win-at</c>).</summary>
    public double? DiagnosticWinAt { get; init; }
}
