using System;
using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// What both visuals share: the things the presenter spawns (with their kind, look, placement,
/// animation, highlight and visibility), the highlight markers drawn with boxes in both, the
/// transport fade, and the per-update clock. Every change is a command to the VR library's scene;
/// the application calls everything inside one batch per update.
/// </summary>
public abstract class SceneVisuals : IVisuals, IDisposable
{
    /// <summary>A spawned thing.</summary>
    protected sealed class Thing
    {
        /// <summary>What it is.</summary>
        public ThingKind Kind;
        /// <summary>Its look.</summary>
        public uint Variant;
        /// <summary>Where it is.</summary>
        public Placement Placement;
        /// <summary>How it moves (null until first set).</summary>
        public Animation? Animation;
        /// <summary>Its mark.</summary>
        public Highlight Highlight;
        /// <summary>Shown.</summary>
        public bool Visible = true;
        /// <summary>Its marker's boxes (made when first marked).</summary>
        public BoxSet Marker;
    }

    private readonly List<BoxShape> _scratch = new List<BoxShape>();
    private (Vector3 Colour, float Amount) _fade;

    /// <summary>Visuals in <paramref name="vr"/>'s scene.</summary>
    /// <param name="vr">The session.</param>
    protected SceneVisuals(VrSession vr)
    {
        Vr = vr ?? throw new ArgumentNullException(nameof(vr));
        Boxes = new BoxPainter(vr);
    }

    /// <summary>The session.</summary>
    protected VrSession Vr { get; }

    /// <summary>Boxes in the scene.</summary>
    protected BoxPainter Boxes { get; }

    /// <summary>The spawned things by id.</summary>
    protected Dictionary<uint, Thing> Things { get; } = new Dictionary<uint, Thing>();

    /// <summary>Seconds since the start, as of the last <see cref="Tick"/>.</summary>
    protected float Time { get; private set; }

    /// <summary>The level loaded last.</summary>
    protected Level? CurrentLevel { get; private set; }

    /// <summary>The environment set last.</summary>
    protected SceneEnvironment Environment { get; private set; }

    /// <inheritdoc />
    public abstract string Name { get; }

    /// <inheritdoc />
    public virtual string QualityLine => null;

    /// <summary>Lines for the summary at the end.</summary>
    public virtual IEnumerable<string> SummaryLines => Array.Empty<string>();

    /// <inheritdoc />
    public virtual (Temple Temple, Walls Walls)? TakeTempleWalls() => null;

    /// <inheritdoc />
    public void LoadLevel(Level level)
    {
        CurrentLevel = level;
        Environment = SceneEnvironment.For(level);
        BuildLevel(level);
    }

    /// <summary>Replaces the scenery with <paramref name="level"/>.</summary>
    /// <param name="level">The level.</param>
    protected abstract void BuildLevel(Level level);

    /// <inheritdoc />
    public virtual void Preload(Level level)
    {
    }

    /// <inheritdoc />
    public void Spawn(uint id, ThingKind kind, uint variant, Placement placement)
    {
        var thing = new Thing { Kind = kind, Variant = variant, Placement = placement };
        Things[id] = thing;
        OnSpawned(id, thing);
    }

    /// <summary>A thing was spawned.</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    protected abstract void OnSpawned(uint id, Thing thing);

    /// <inheritdoc />
    public void SetPlacement(uint id, Placement placement)
    {
        if (Things.TryGetValue(id, out Thing thing))
        {
            thing.Placement = placement;
            OnPlaced(id, thing);
        }
    }

    /// <summary>A thing moved.</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    protected abstract void OnPlaced(uint id, Thing thing);

    /// <inheritdoc />
    public void SetAnimation(uint id, Animation animation)
    {
        if (Things.TryGetValue(id, out Thing thing))
        {
            Animation? before = thing.Animation;
            thing.Animation = animation;
            OnAnimation(id, thing, before);
        }
    }

    /// <summary>A thing's animation was set (<paramref name="before"/>: the one before, null at first).</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    /// <param name="before">Its previous animation.</param>
    protected abstract void OnAnimation(uint id, Thing thing, Animation? before);

    /// <inheritdoc />
    public void SetHighlight(uint id, Highlight highlight)
    {
        if (Things.TryGetValue(id, out Thing thing))
        {
            thing.Highlight = highlight;
            OnHighlight(id, thing);
            if (PlaceholderBoxes.MarkerColour(highlight) == null)
            {
                thing.Marker?.Hide();
            }
            else
            {
                thing.Marker ??= new BoxSet(Boxes);
                DrawMarker(thing);
            }
        }
    }

    /// <summary>A thing's highlight was set.</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    protected virtual void OnHighlight(uint id, Thing thing)
    {
    }

    /// <inheritdoc />
    public void SetVisible(uint id, bool visible)
    {
        if (Things.TryGetValue(id, out Thing thing) && thing.Visible != visible)
        {
            thing.Visible = visible;
            OnVisible(id, thing);
        }
    }

    /// <summary>A thing was shown or hidden.</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    protected abstract void OnVisible(uint id, Thing thing);

    /// <inheritdoc />
    public void Remove(uint id)
    {
        if (Things.Remove(id, out Thing thing))
        {
            thing.Marker?.Dispose();
            OnRemoved(id, thing);
        }
    }

    /// <summary>A thing was removed.</summary>
    /// <param name="id">Its id.</param>
    /// <param name="thing">It.</param>
    protected abstract void OnRemoved(uint id, Thing thing);

    /// <inheritdoc />
    public void SetEnvironment(in SceneEnvironment environment)
    {
        Environment = environment;
        // The transport's fade: a colour over the whole view; while it covers the view fully
        // the library skips drawing the scene, so the level changes behind it at no GPU cost.
        Vector4 o = environment.Overlay;
        var fade = (new Vector3(o.X, o.Y, o.Z), Math.Clamp(o.W, 0f, 1f));
        if (fade != _fade)
        {
            _fade = fade;
            // The Rust game laid an sRGB picture over the view; the library's fade colour is
            // linear light: the same colour, converted (and quantised as the picture was).
            // The library lays the fade over the scene, the panels and the controllers in the hand
            // (as the Rust game's fade covered its view and controllers), under what activation
            // and the menu need.
            Vr.Scene.Fade = fade.Item2 <= 0f ? null : new FadeSettings { Color = new Color4(Linear(o.X), Linear(o.Y), Linear(o.Z)), Amount = MathF.Round(fade.Item2 * 255f) / 255f };
        }
        OnEnvironment();
    }

    /// <summary>An sRGB colour component (0 to 1) in linear light, quantised to a byte first (as the Rust game's
    /// overlay picture was).</summary>
    /// <param name="c">The sRGB component.</param>
    /// <returns>The linear component.</returns>
    protected static float Linear(float c)
    {
        float s = MathF.Round(Math.Clamp(c, 0f, 1f) * 255f) / 255f;
        return s <= 0.04045f ? s / 12.92f : MathF.Pow((s + 0.055f) / 1.055f, 2.4f);
    }

    /// <summary>The environment changed (it is set every update; send only what differs).</summary>
    protected virtual void OnEnvironment()
    {
    }

    /// <summary>
    /// The per-update drawing of what moves by itself: the markers' pulse and turn (and the
    /// placeholder animals' legs and wings). Called once per update after the presenter.
    /// </summary>
    /// <param name="time">Seconds since the start.</param>
    public virtual void Tick(float time)
    {
        Time = time;
        foreach (Thing thing in Things.Values)
        {
            if (thing.Marker != null && PlaceholderBoxes.MarkerColour(thing.Highlight) != null)
            {
                DrawMarker(thing);
            }
        }
    }

    private void DrawMarker(Thing thing)
    {
        if (thing.Kind.IsAvian || PlaceholderBoxes.MarkerColour(thing.Highlight) is not Vector3 colour || !thing.Visible)
        {
            thing.Marker?.Hide();
            return;
        }
        _scratch.Clear();
        PlaceholderBoxes.Marker(thing.Kind.Species, thing.Placement.Position, colour, Time, _scratch);
        thing.Marker.Set(_scratch);
    }

    /// <inheritdoc />
    public virtual void Dispose()
    {
        GC.SuppressFinalize(this);
    }
}
