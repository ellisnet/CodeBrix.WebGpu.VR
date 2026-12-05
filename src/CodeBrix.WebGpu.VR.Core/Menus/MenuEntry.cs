using System;

namespace CodeBrix.WebGpu.VR;

/// <summary>
/// An entry of the library's hold-MENU menu: a built-in (negative id, acted on by the library) or one of the
/// application's (id 0 or more; the application is told when it is chosen).
/// </summary>
public sealed class MenuEntry
{
    /// <summary>The id of the built-in RESUME (closes the menu).</summary>
    public const int ResumeId = -1;

    /// <summary>The id of the built-in REALIGN (parks every controller for a new activation).</summary>
    public const int RealignId = -2;

    /// <summary>The id of the built-in RECENTRE (straight ahead, the floor re-calibrated).</summary>
    public const int RecentreId = -3;

    /// <summary>
    /// An entry of the application.
    /// </summary>
    /// <param name="id">Its id, 0 or more (reported in <see cref="VrEventKind.MenuChosen"/>).</param>
    /// <param name="label">What it says (the library's dot font draws A-Z, 0-9 and common punctuation).</param>
    public MenuEntry(int id, string label)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(id);
        ArgumentException.ThrowIfNullOrWhiteSpace(label);
        Id = id;
        Label = label;
    }

    // The built-ins (negative ids; their labels are the library's).
    private MenuEntry(string label, int id)
    {
        Id = id;
        Label = label;
    }

    /// <summary>The built-in RESUME.</summary>
    public static MenuEntry Resume { get; } = new MenuEntry("RESUME", ResumeId);

    /// <summary>The built-in REALIGN.</summary>
    public static MenuEntry Realign { get; } = new MenuEntry("REALIGN", RealignId);

    /// <summary>The built-in RECENTRE.</summary>
    public static MenuEntry Recentre { get; } = new MenuEntry("RECENTRE", RecentreId);

    /// <summary>Its id (negative: a built-in).</summary>
    public int Id { get; }

    /// <summary>What it says.</summary>
    public string Label { get; }

    /// <summary>Whether it is a built-in.</summary>
    public bool IsBuiltIn => Id < 0;

    /// <inheritdoc/>
    public override string ToString() => Label + " (" + Id + ")";
}
