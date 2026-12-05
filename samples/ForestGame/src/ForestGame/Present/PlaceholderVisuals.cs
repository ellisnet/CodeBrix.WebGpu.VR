using System.Collections.Generic;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// Placeholder visuals: everything made of boxes (trees as tall trunks with green tiers or crowns,
/// the animals small boxes in their species' colours at their real sizes, the Avian a body with
/// two flapping wings, a temple a simple hall of columns), lit as the Rust game's box renderer
/// lights them. Quick to start, and what the tests draw without the asset folder.
/// </summary>
public sealed class PlaceholderVisuals : SceneVisuals
{
    /// <summary>The box renderer's light: the way towards the sun.</summary>
    public static readonly Vector3 TowardsSun = new Vector3(0.37f, 0.86f, 0.35f);

    /// <summary>The box renderer's sun strength.</summary>
    public const float Sun = 0.68f;

    /// <summary>The box renderer's ambient light.</summary>
    public const float Ambient = 0.32f;

    private readonly BoxSet _level;
    private readonly Dictionary<uint, BoxSet> _things = new Dictionary<uint, BoxSet>();
    private readonly List<BoxShape> _scratch = new List<BoxShape>();
    private readonly Dictionary<(Vector3, Vector3, float), Ground> _grounds = new Dictionary<(Vector3, Vector3, float), Ground>();
    private SceneEnvironment? _sent;

    /// <summary>Placeholder visuals in <paramref name="vr"/>'s scene.</summary>
    /// <param name="vr">The session.</param>
    public PlaceholderVisuals(VrSession vr) : base(vr)
    {
        _level = new BoxSet(Boxes);
        Vr.Scene.Lighting = new SceneLighting
        {
            LightDirection = -TowardsSun,
            LightColor = new Color4(Sun, Sun, Sun),
            LightIntensity = 1f,
            AmbientColor = new Color4(Ambient, Ambient, Ambient),
            AmbientGroundColor = new Color4(Ambient, Ambient, Ambient),
            Exposure = 1f,
        };
        Vr.Scene.ToneMapping = new ToneMapping { Operator = ToneMapOperator.Clamp };
    }

    /// <inheritdoc />
    public override string Name => "placeholder boxes";

    /// <summary>The boxes of the level now.</summary>
    public int LevelBoxes { get; private set; }

    /// <summary>The boxes of the things (animals, the Avian, markers) drawn in the last update.</summary>
    public int ThingBoxes { get; private set; }

    /// <inheritdoc />
    protected override void BuildLevel(Level level)
    {
        List<BoxShape> boxes = level.IsTemple ? PlaceholderBoxes.Temple(level.Temple) : PlaceholderBoxes.Forest(level.Forest);
        _level.Set(boxes);
        LevelBoxes = boxes.Count;
        _sent = null;
        OnEnvironment();
    }

    /// <inheritdoc />
    protected override void OnEnvironment()
    {
        SceneEnvironment e = Environment;
        if (_sent is SceneEnvironment s && s.SkyZenith == e.SkyZenith && s.FogColour == e.FogColour && s.Ground1 == e.Ground1 && s.FogStart == e.FogStart)
        {
            return;
        }
        _sent = e;
        Vr.Scene.Sky = new SkySettings { Zenith = e.SkyZenith, Horizon = e.SkyHorizon, SunDisc = false };
        Vr.Scene.Fog = new Fog { Color = new Color4(e.FogColour.X, e.FogColour.Y, e.FogColour.Z), Start = e.FogStart, End = e.FogEnd, MaxAmount = e.FogMax };
        // An endless ground in two colours in patches; the box renderer drew the colours as
        // they are, so they are divided by the light falling on a flat ground here.
        float lit = Sun * TowardsSun.Y + Ambient;
        var key = (e.Ground1, e.Ground2, e.GroundScale);
        if (!_grounds.TryGetValue(key, out Ground ground))
        {
            ground = Vr.Graphics.CreateGround(new GroundSettings
            {
                Size = 0f,
                Primary = new GroundMaterial { Tint = new Color4(e.Ground1.X / lit, e.Ground1.Y / lit, e.Ground1.Z / lit) },
                Secondary = new GroundMaterial { Tint = new Color4(e.Ground2.X / lit, e.Ground2.Y / lit, e.Ground2.Z / lit) },
                PatchSize = e.GroundScale,
            });
            _grounds[key] = ground;
        }
        Vr.Scene.Ground = ground;
    }

    /// <inheritdoc />
    protected override void OnSpawned(uint id, Thing thing) => _things[id] = new BoxSet(Boxes);

    /// <inheritdoc />
    protected override void OnPlaced(uint id, Thing thing)
    {
    }

    /// <inheritdoc />
    protected override void OnAnimation(uint id, Thing thing, Animation? before)
    {
    }

    /// <inheritdoc />
    protected override void OnVisible(uint id, Thing thing)
    {
        if (!thing.Visible && _things.TryGetValue(id, out BoxSet set))
        {
            set.Hide();
        }
    }

    /// <inheritdoc />
    protected override void OnRemoved(uint id, Thing thing)
    {
        if (_things.Remove(id, out BoxSet set))
        {
            set.Dispose();
        }
    }

    /// <inheritdoc />
    public override void Tick(float time)
    {
        base.Tick(time);
        int boxes = 0;
        foreach ((uint id, BoxSet set) in _things)
        {
            Thing th = Things[id];
            if (!th.Visible)
            {
                continue;
            }
            _scratch.Clear();
            Placement p = th.Placement;
            Animation animation = th.Animation ?? Animation.Idle;
            if (th.Kind.IsAvian)
            {
                (float phase, float amplitude) = animation.Kind == AnimationKind.Fly ? (animation.Phase, animation.Amplitude) : (0f, 0.2f);
                PlaceholderBoxes.Avian(p.Position, p.Heading, phase, amplitude, _scratch);
            }
            else
            {
                PlaceholderBoxes.Animal(th.Kind.Species, th.Variant, p.Position, p.Heading, animation, time, _scratch);
            }
            set.Set(_scratch);
            boxes += _scratch.Count;
        }
        ThingBoxes = boxes;
    }

    /// <inheritdoc />
    public override IEnumerable<string> SummaryLines => new[] { $"placeholder boxes: {LevelBoxes} in the level, {Boxes.InstancesMade} mesh instances made in all" };
}
