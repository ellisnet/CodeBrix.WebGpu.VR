using System.Collections.Generic;
using ForestGame.Rules.Present;

namespace ForestGame.Rules.Tests;

/// <summary>Visuals that only record what they were asked (the tests' stand-in for the models).</summary>
internal sealed class RecordingVisuals : IVisuals
{
    public readonly List<Level> Loaded = new List<Level>();
    public readonly List<Level> Preloaded = new List<Level>();
    public readonly HashSet<uint> Things = new HashSet<uint>();
    public SceneEnvironment Environment;

    public string Name => "recording";

    public void LoadLevel(Level level) => Loaded.Add(level);

    public void Preload(Level level) => Preloaded.Add(level);

    public void Spawn(uint id, ThingKind kind, uint variant, Placement placement) => Things.Add(id);

    public void SetPlacement(uint id, Placement placement)
    {
    }

    public void SetAnimation(uint id, Animation animation)
    {
    }

    public void SetHighlight(uint id, Highlight highlight)
    {
    }

    public void SetVisible(uint id, bool visible)
    {
    }

    public void Remove(uint id) => Things.Remove(id);

    public void SetEnvironment(in SceneEnvironment environment) => Environment = environment;
}
