using ForestGame.Rules.Sim;

namespace ForestGame.Rules.Present;

/// <summary>
/// The visual side of the game: load the forest or a temple; spawn, move and remove things by
/// kind and variant, set their animation and highlight; sky, ground and fog. (The Rust game's
/// <c>Visuals</c> without what the VR library now does itself: the GPU, rendering, panels,
/// pointing rays, controller ghosts and the comfort vignette.)
/// </summary>
public interface IVisuals
{
    /// <summary>A short name for the start-up lines ("placeholder boxes", ...).</summary>
    string Name { get; }

    /// <summary>The visual quality settings in force, for the start-up lines (null: none).</summary>
    string QualityLine => null;

    /// <summary>A temple's walls found from its geometry since the last call (for the simulation).</summary>
    /// <returns>The temple and its walls, or null.</returns>
    (Temple Temple, Walls Walls)? TakeTempleWalls() => null;

    /// <summary>Replaces the scenery with a level (things spawned stay).</summary>
    /// <param name="level">The level.</param>
    void LoadLevel(Level level);

    /// <summary>A level that will be needed later (the temple): start loading it now, in the background if possible.</summary>
    /// <param name="level">The level.</param>
    void Preload(Level level)
    {
    }

    /// <summary>Adds a thing.</summary>
    /// <param name="id">Its handle.</param>
    /// <param name="kind">What it is.</param>
    /// <param name="variant">Which look.</param>
    /// <param name="placement">Where.</param>
    void Spawn(uint id, ThingKind kind, uint variant, Placement placement);

    /// <summary>Moves a thing.</summary>
    /// <param name="id">Its handle.</param>
    /// <param name="placement">Where.</param>
    void SetPlacement(uint id, Placement placement);

    /// <summary>Sets a thing's animation.</summary>
    /// <param name="id">Its handle.</param>
    /// <param name="animation">The animation.</param>
    void SetAnimation(uint id, Animation animation);

    /// <summary>Marks a thing.</summary>
    /// <param name="id">Its handle.</param>
    /// <param name="highlight">The mark.</param>
    void SetHighlight(uint id, Highlight highlight);

    /// <summary>Shows or hides a thing.</summary>
    /// <param name="id">Its handle.</param>
    /// <param name="visible">Whether it is shown.</param>
    void SetVisible(uint id, bool visible);

    /// <summary>Removes a thing.</summary>
    /// <param name="id">Its handle.</param>
    void Remove(uint id);

    /// <summary>Sky, ground, fog and a full-view fade.</summary>
    /// <param name="environment">The environment.</param>
    void SetEnvironment(in SceneEnvironment environment);
}
