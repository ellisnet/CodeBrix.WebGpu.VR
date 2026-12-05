namespace ForestGame.Rules.Sim;

/// <summary>An animal species of the forest.</summary>
public enum Species
{
    /// <summary>Bunny (rabbit).</summary>
    Bunny,
    /// <summary>Beaver.</summary>
    Beaver,
    /// <summary>Raccoon.</summary>
    Raccoon,
    /// <summary>Fox.</summary>
    Fox,
    /// <summary>Deer.</summary>
    Deer,
}

/// <summary>The animals' points, real-world sizes, pace and voice timing.</summary>
public static class SpeciesInfo
{
    /// <summary>Every species, in the game's order.</summary>
    public static readonly Species[] All = { Species.Bunny, Species.Beaver, Species.Raccoon, Species.Fox, Species.Deer };

    /// <summary>
    /// Points for handing one to the Avian (mostly more for bigger animals; the raccoon, smaller
    /// than the beaver, scores as much as the fox).
    /// </summary>
    /// <param name="s">The species.</param>
    /// <returns>Its points.</returns>
    public static uint Points(this Species s) => s switch
    {
        Species.Bunny => 5,
        Species.Beaver => 8,
        Species.Raccoon => 12,
        Species.Fox => 12,
        _ => 15,
    };

    /// <summary>Body length, nose to tail, metres.</summary>
    /// <param name="s">The species.</param>
    /// <returns>Metres.</returns>
    public static float Length(this Species s) => s switch
    {
        Species.Bunny => 0.3f,
        Species.Beaver => 0.8f,
        Species.Raccoon => 0.6f,
        Species.Fox => 0.9f,
        _ => 1.4f,
    };

    /// <summary>Height of the back (shoulder) above the ground, metres.</summary>
    /// <param name="s">The species.</param>
    /// <returns>Metres.</returns>
    public static float Height(this Species s) => s switch
    {
        Species.Bunny => 0.2f,
        Species.Beaver => 0.3f,
        Species.Raccoon => 0.3f,
        Species.Fox => 0.4f,
        _ => 0.9f,
    };

    /// <summary>Body width, metres.</summary>
    /// <param name="s">The species.</param>
    /// <returns>Metres.</returns>
    public static float Width(this Species s) => s switch
    {
        Species.Bunny => 0.15f,
        Species.Beaver => 0.3f,
        Species.Raccoon => 0.25f,
        Species.Fox => 0.2f,
        _ => 0.35f,
    };

    /// <summary>Lazy walking speed, metres per second.</summary>
    /// <param name="s">The species.</param>
    /// <returns>Metres per second.</returns>
    public static float WalkSpeed(this Species s) => s switch
    {
        Species.Bunny => 0.45f,
        Species.Beaver => 0.22f,
        Species.Raccoon => 0.32f,
        Species.Fox => 0.45f,
        _ => 0.4f,
    };

    /// <summary>Seconds between calls: shortest and longest.</summary>
    /// <param name="s">The species.</param>
    /// <returns>(shortest, longest) seconds.</returns>
    public static (float Shortest, float Longest) CallInterval(this Species s) => s switch
    {
        Species.Bunny => (3f, 6f),
        Species.Beaver => (4f, 8f),
        Species.Raccoon => (3f, 6.5f),
        Species.Fox => (4f, 8f),
        _ => (5f, 9f),
    };

    /// <summary>How many live in a forest.</summary>
    /// <param name="s">The species.</param>
    /// <returns>The count.</returns>
    public static int Count(this Species s) => s switch
    {
        Species.Bunny => 6,
        Species.Beaver => 4,
        Species.Raccoon => 5,
        Species.Fox => 4,
        _ => 3,
    };

    /// <summary>Lower-case name.</summary>
    /// <param name="s">The species.</param>
    /// <returns>"bunny", "beaver", "raccoon", "fox" or "deer".</returns>
    public static string Name(this Species s) => s switch
    {
        Species.Bunny => "bunny",
        Species.Beaver => "beaver",
        Species.Raccoon => "raccoon",
        Species.Fox => "fox",
        _ => "deer",
    };
}
