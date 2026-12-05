using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR;
using CodeBrix.WebGpu.VR.Graphics;
using ForestGame.Rules.Maths;
using ForestGame.Rules.Present;
using ForestGame.Rules.Sim;

namespace ForestGame.Present;

/// <summary>
/// The real visuals: the glTF models of the asset folder (Oregon forest trees in the wind, ferns,
/// boulders, logs and stumps, the five animals, the Avian, the four temples, the PBR grounds),
/// loaded in C# and drawn by the VR library, with the highlight markers drawn as boxes.
/// </summary>
/// <remarks>
/// The models are loaded once at the start (<see cref="LoadAll"/>), under the library's loading
/// display (<see cref="App.GameSession"/>). Nothing is loaded while the forest is played: the temple
/// the player reaches is loaded when the transport's fade is fully white, under a loading display of
/// the same warm white (no line), at full speed, and shown once it is ready and warmed - the
/// "reward being prepared" moment, with the win chime playing. A restart from a temple builds the
/// forest again under a dark loading field. Nothing here waits for the GPU.
/// </remarks>
public sealed class ModelVisuals : SceneVisuals
{
    /// <summary>The tree models of each kind: species folder and variant (level-of-detail pairs with their <c>_distant</c> twins).</summary>
    public static readonly (TreeKind Kind, (string Species, string Variant)[] Models)[] TreeModels =
    {
        (TreeKind.DouglasFir, new[] { ("douglas_fir", "05"), ("douglas_fir", "15"), ("western_hemlock", "09"), ("western_hemlock", "22") }),
        (TreeKind.RedCedar, new[] { ("western_redcedar", "05"), ("western_redcedar", "15") }),
        (TreeKind.BigleafMaple, new[] { ("bigleaf_maple", "02"), ("bigleaf_maple", "05") }),
        (TreeKind.RedAlder, new[] { ("red_alder", "02"), ("red_alder", "05") }),
    };

    /// <summary>The forest-floor detail models of each kind.</summary>
    public static readonly (DetailKind Kind, string[] Names)[] DetailModels =
    {
        (DetailKind.Boulder, new[] { "mossy_boulder_01", "mossy_boulder_02", "mossy_boulder_03" }),
        (DetailKind.Log, new[] { "fallen_cedar_log_01", "fallen_cedar_log_02" }),
        (DetailKind.Stump, new[] { "cedar_stump_01", "cedar_stump_02" }),
        (DetailKind.Fern, new[] { "swordfern_clump_01", "swordfern_clump_03", "swordfern_clump_05" }),
    };

    /// <summary>The forest ground's colour multiplier: its soil image alone reads pale beige in the game's light; darker and a little greener it reads as shaded woodland soil.</summary>
    public static readonly Vector3 ForestGroundTint = new Vector3(0.55f, 0.68f, 0.5f);

    /// <summary>The forest's ambient light from above (light scattered under the canopy reaches the shaded sides of the trunks).</summary>
    public static readonly Vector3 ForestSkyAmbient = new Vector3(0.58f, 0.64f, 0.7f);

    /// <summary>The forest's ambient light from below.</summary>
    public static readonly Vector3 ForestGroundAmbient = new Vector3(0.26f, 0.26f, 0.2f);

    /// <summary>The temples' ambient light from above (the renderer's default).</summary>
    public static readonly Vector3 TempleSkyAmbient = new Vector3(0.40f, 0.48f, 0.60f);

    /// <summary>The temples' ambient light from below (the renderer's default).</summary>
    public static readonly Vector3 TempleGroundAmbient = new Vector3(0.16f, 0.17f, 0.12f);

    /// <summary>The transport's warm white (the presenter's overlay colour), in linear light: the loading field the
    /// temple loads under, so the white the player sees does not change when the loading display takes over.</summary>
    public static readonly Color4 TransportWhite = new Color4(Linear(1f), Linear(0.96f), Linear(0.88f));

    /// <summary>How the temple loads: under the transport's white, with no line, at once (the fade is already white),
    /// fading out over the white the transport still holds.</summary>
    public static LoadingOptions TempleLoading => new LoadingOptions { Color = TransportWhite, ShowText = false, FadeIn = TimeSpan.Zero, FadeOut = TimeSpan.FromSeconds(0.3) };

    /// <summary>How a restart from a temple builds the forest again: a cut to the loading display's dark field (no
    /// line: it takes well under a second), then a fade into the forest.</summary>
    public static LoadingOptions RestartLoading => new LoadingOptions { ShowText = false, FadeIn = TimeSpan.Zero, FadeOut = TimeSpan.FromSeconds(0.4) };

    /// <summary>A model fitted to the game's sizes: its scale, and the model-space point the game places (feet or body centre).</summary>
    private readonly record struct Fitted(Model Model, float Scale, Vector3 Anchor);

    private readonly string _assets;
    private readonly Quality _quality;
    private readonly Dictionary<TreeKind, List<Model[]>> _trees = new Dictionary<TreeKind, List<Model[]>>();
    private readonly Dictionary<DetailKind, List<(Model Near, Model Far, float Extent)>> _details = new Dictionary<DetailKind, List<(Model, Model, float)>>();
    private readonly Dictionary<Species, Fitted> _animals = new Dictionary<Species, Fitted>();
    private readonly Dictionary<uint, ModelInstance> _instances = new Dictionary<uint, ModelInstance>();
    private readonly Dictionary<Temple, (Model Model, Walls Walls, double Seconds)> _temples = new Dictionary<Temple, (Model, Walls, double)>();
    private readonly List<(string Name, int Before, int After)> _simplified = new List<(string, int, int)>();
    private readonly List<string> _errors = new List<string>();
    private readonly List<IDisposable> _levelParts = new List<IDisposable>();
    private bool _built;
    private Fitted? _avian;
    private Ground _forestGround;
    private Ground _meadowGround;
    private bool _inTemple;
    private readonly HashSet<Temple> _wallsTaken = new HashSet<Temple>();
    private double _loadSeconds;
    private double? _templeLoadSeconds;
    private (bool Temple, Vector3 Zenith, Vector3 Fog)? _lookSent;

    /// <summary>Model visuals in <paramref name="vr"/>'s scene, drawn at <paramref name="quality"/>.</summary>
    /// <param name="vr">The session.</param>
    /// <param name="assets">The asset folder.</param>
    /// <param name="quality">The quality.</param>
    public ModelVisuals(VrSession vr, string assets, Quality quality) : base(vr)
    {
        _assets = assets ?? throw new ArgumentNullException(nameof(assets));
        _quality = quality ?? new Quality();
    }

    /// <inheritdoc />
    public override string Name => "the asset folder's glTF models (CodeBrix.WebGpu.VR)";

    /// <inheritdoc />
    public override string QualityLine => _quality.Describe();

    /// <summary>How long <see cref="LoadAll"/> took, seconds.</summary>
    public double LoadSeconds => _loadSeconds;

    /// <summary>Errors met while loading (also in the summary).</summary>
    public IReadOnlyList<string> Errors => _errors;

    /// <summary>The temple models loaded so far (for tests).</summary>
    internal Model TempleModel(Temple t) => _temples.TryGetValue(t, out var loaded) ? loaded.Model : null;

    /// <summary>The temples loaded so far and how long each took to read, decode and hand over, seconds.</summary>
    public IEnumerable<(Temple Temple, double Seconds)> TempleLoads => _temples.Select(kv => (kv.Key, kv.Value.Seconds));

    private string Asset(string relative) => Path.Combine(_assets, relative);

    /// <summary>
    /// Loads every model of the forest, the animals and the Avian, and makes both grounds (they
    /// stay, so that changing level loads nothing). Runs on the calling thread (glTF reading and
    /// texture decoding in C#); the library uploads on its loading thread.
    /// </summary>
    public void LoadAll()
    {
        var watch = Stopwatch.StartNew();
        Quality q = _quality;
        // Under the loading display the library uploads at full speed whatever pace is asked for;
        // the gentle pace stays for a load outside it.
        UploadPace pace = UploadPace.Gentle;
        var trees = new ModelLoadOptions { MaxTextureSize = q.TreeTexture, UploadPace = pace };
        var small = new ModelLoadOptions { MaxTextureSize = q.SmallTexture, UploadPace = pace };
        foreach ((TreeKind kind, (string species, string v)[] variants) in TreeModels)
        {
            var pairs = new List<Model[]>();
            foreach ((string species, string v) in variants)
            {
                string near = Asset($"trees/{species}/{species}_{v}.gltf");
                string far = Asset($"trees/{species}/{species}_{v}_distant.gltf");
                pairs.Add(Vr.Graphics.LoadModels(new[] { near, far }, trees).ToArray());
            }
            _trees[kind] = pairs;
        }
        foreach ((DetailKind kind, string[] names) in DetailModels)
        {
            var models = new List<(Model, Model, float)>();
            foreach (string name in names)
            {
                Model near = Vr.Graphics.LoadModel(Asset($"details/Models/{name}.gltf"), small);
                Model far = null;
                // Boulders, logs and stumps (about 9,600 to 20,600 triangles each) beyond
                // DetailLod metres: a copy simplified at load (the files are not changed).
                if (kind != DetailKind.Fern && q.DetailLod > 0f)
                {
                    far = near.CreateSimplified(q.DetailCell);
                    _simplified.Add((name, near.TriangleCount, far.TriangleCount));
                }
                Vector3 e = near.BoundsMax - near.BoundsMin;
                models.Add((near, far, MathF.Max(MathF.Max(MathF.Max(e.X, e.Y), e.Z), 0.01f)));
            }
            _details[kind] = models;
        }
        foreach (Species s in SpeciesInfo.All)
        {
            Model m = Vr.Graphics.LoadModel(Asset(GameAssets.AnimalFile(s)), small);
            float length = MathF.Max(MathF.Max(m.BoundsMax.Z - m.BoundsMin.Z, m.BoundsMax.X - m.BoundsMin.X), 0.01f);
            var feet = new Vector3((m.BoundsMin.X + m.BoundsMax.X) * 0.5f, m.BoundsMin.Y, (m.BoundsMin.Z + m.BoundsMax.Z) * 0.5f);
            _animals[s] = new Fitted(m, s.Length() / length, feet);
        }
        Model avian = Vr.Graphics.LoadModel(Asset("avian/avian.glb"), small);
        float height = MathF.Max(avian.BoundsMax.Y - avian.BoundsMin.Y, 0.01f);
        // Human sized (1.75 m tall), placed by Her body's centre.
        _avian = new Fitted(avian, 1.75f / height, (avian.BoundsMin + avian.BoundsMax) * 0.5f);
        _forestGround = Vr.Graphics.CreateGround(GroundOf(("forest_ground_05", ForestGroundTint), q.GroundPatches ? ("forest_leaves_02", Vector3.One) : null, q.SmallTexture));
        _meadowGround = Vr.Graphics.CreateGround(GroundOf(("leafy_grass", Vector3.One), ("forest_floor", Vector3.One), q.SmallTexture));
        _loadSeconds = watch.Elapsed.TotalSeconds;
    }

    /// <summary>Every model loaded at the start has arrived on the GPU.</summary>
    public bool AllReady
        => _trees.Values.All(l => l.All(p => p[0].IsReady && p[1].IsReady))
           && _details.Values.All(l => l.All(d => d.Near.IsReady && (d.Far == null || d.Far.IsReady)))
           && _animals.Values.All(a => a.Model.IsReady) && (_avian?.Model.IsReady ?? false);

    private GroundSettings GroundOf((string Name, Vector3 Tint) primary, (string Name, Vector3 Tint)? secondary, int maxSize)
    {
        GroundMaterial Material((string Name, Vector3 Tint) m)
        {
            string t = Asset("ground/Textures/");
            string diffuse = m.Name == "forest_leaves_02" ? m.Name + "_diffuse_2k.jpg" : m.Name + "_diff_2k.jpg";
            return new GroundMaterial
            {
                BaseColor = Vr.Graphics.CreateTextureFromFile(t + diffuse, new TextureLoadOptions { MaxSize = maxSize }),
                Normal = Vr.Graphics.CreateTextureFromFile(t + m.Name + "_nor_gl_2k.jpg", new TextureLoadOptions { ColorSpace = TextureColorSpace.Linear, MaxSize = maxSize }),
                Arm = Vr.Graphics.CreateTextureFromFile(t + m.Name + "_arm_2k.jpg", new TextureLoadOptions { ColorSpace = TextureColorSpace.Linear, MaxSize = maxSize }),
                TileSize = 3f,
                Tint = new Color4(m.Tint.X, m.Tint.Y, m.Tint.Z),
            };
        }
        return new GroundSettings
        {
            Center = Vector2.Zero,
            Size = 400f,
            Height = 0f,
            Primary = Material(primary),
            Secondary = secondary is (string, Vector3) s ? Material(s) : null,
            PatchSize = 10f,
        };
    }

    private RenderQuality QualityFor(bool temple)
    {
        Quality q = _quality;
        return temple
            ? new RenderQuality { DrawDistance = 400f, AnimationDistance = 400f, NormalMaps = q.TempleNormalMaps, Specular = q.TempleSpecular, DepthPrepass = q.TempleDepthPrepass, HiddenAreaMask = q.Mask }
            : new RenderQuality { DrawDistance = q.TreeDistance, AnimationDistance = q.AnimationDistance, NormalMaps = q.NormalMaps, Specular = q.Specular, DepthPrepass = q.DepthPrepass, HiddenAreaMask = q.Mask };
    }

    private void ClearLevel()
    {
        foreach (IDisposable part in _levelParts)
        {
            part.Dispose();
        }
        _levelParts.Clear();
    }

    /// <inheritdoc />
    protected override void BuildLevel(Level level)
    {
        // A level change after the start happens under the library's loading display (the start's own
        // is the game session's): the temple's model is loaded here, at full speed, and the world is shown
        // once everything is ready and warmed (the scene's first frame does not stall).
        bool change = _built;
        _built = true;
        if (change)
        {
            Vr.Loading.Begin(level.IsTemple ? TempleLoading : RestartLoading);
        }
        ClearLevel();
        if (level.IsTemple)
        {
            Vr.Scene.Ground = _meadowGround;
            Vr.Scene.Quality = QualityFor(true);
            _inTemple = true;
            PlaceTemple(level.Temple);
        }
        else
        {
            BuildForest(level.Forest);
            Vr.Scene.Ground = _forestGround;
            Vr.Scene.Quality = QualityFor(false);
            _inTemple = false;
        }
        _lookSent = null;
        OnEnvironment();
        if (change)
        {
            App.GameSession.CollectLoadingGarbage();
            Vr.Loading.EndWhenReady();
        }
    }

    private void BuildForest(Forest forest)
    {
        Quality q = _quality;
        var rng = new Rng(forest.Seed ^ 0x7ee5UL);
        foreach (Tree t in forest.Trees)
        {
            if (!_trees.TryGetValue(t.Kind, out List<Model[]> pairs) || pairs.Count == 0)
            {
                continue;
            }
            // The simulation's model and scale: its collision is this trunk.
            Model[] pair = pairs[(int)(t.Variant % (uint)pairs.Count)];
            Matrix4x4 world = Matrix4x4.CreateScale(t.Scale) * Matrix4x4.CreateRotationY(t.Yaw) * Matrix4x4.CreateTranslation(t.Position);
            ModelInstance near = pair[0].CreateInstance();
            ModelInstance far = pair[1].CreateInstance();
            // Hard switches (FadeBand 0), as the Rust game draws them.
            var lod = new LodInstance(world, new[] { new LodLevel(near, q.LodSwitch), new LodLevel(far, float.PositiveInfinity) }) { Hysteresis = 3f / q.LodSwitch, FadeBand = 0f };
            Vr.Scene.Add(lod);
            // The wind: one of the two clips at a random phase (the same draws as the Rust game,
            // so a seed gives the same swaying forest).
            string clip = rng.Chance(0.5f) ? "Breeze" : "GentleGust";
            if (pair[0].FindAnimation(clip) >= 0)
            {
                near.Animation.Play(clip, AnimationLoopMode.Loop, 1f, rng.Range(0f, 24f));
            }
            _levelParts.Add(lod);
            _levelParts.Add(near);
            _levelParts.Add(far);
        }
        for (int i = 0; i < forest.Details.Count; i++)
        {
            Detail d = forest.Details[i];
            // A share of the ferns, spread evenly (a fixed pattern by index).
            if (d.Kind == DetailKind.Fern && Glam.Fract(i * 0.618034f) >= q.FernShare)
            {
                continue;
            }
            if (!_details.TryGetValue(d.Kind, out var models) || models.Count == 0)
            {
                continue;
            }
            (Model nearModel, Model farModel, float extent) = models[(int)(d.Variant % (uint)models.Count)];
            // Sized to the game's collision size for what blocks walking; ferns as modelled (the rules know
            // the same scale: an obstacle's top, which the player can stand on, is the drawn model's).
            float scale = WorldConstants.DetailScale(d.Kind, d.Size, extent);
            Matrix4x4 world = Matrix4x4.CreateScale(scale) * Matrix4x4.CreateRotationY(d.Yaw) * Matrix4x4.CreateTranslation(d.Position);
            float drawDistance = d.Kind == DetailKind.Fern ? q.FernDistance : q.DetailDistance;
            ModelInstance near = nearModel.CreateInstance();
            _levelParts.Add(near);
            LodInstance lod;
            if (farModel != null)
            {
                ModelInstance far = farModel.CreateInstance();
                _levelParts.Add(far);
                lod = new LodInstance(world, new[] { new LodLevel(near, q.DetailLod), new LodLevel(far, drawDistance) }) { Hysteresis = 1f / q.DetailLod, FadeBand = 0f };
            }
            else
            {
                lod = new LodInstance(world, new[] { new LodLevel(near, drawDistance) }) { Hysteresis = 0f, FadeBand = 0f };
            }
            Vr.Scene.Add(lod);
            _levelParts.Add(lod);
        }
    }

    /// <summary>
    /// Loads a temple's model (once; read and decoded here, handed to the library, which uploads it at full speed
    /// under the loading display), finds its walls and places it with its sacred flame burning.
    /// </summary>
    /// <param name="t">The temple.</param>
    private void PlaceTemple(Temple t)
    {
        if (!_temples.TryGetValue(t, out var loaded))
        {
            var watch = Stopwatch.StartNew();
            try
            {
                var options = new ModelLoadOptions { MaxTextureSize = _quality.TempleTexture, SimplifyCell = _quality.TempleSimplify };
                Model model = Vr.Graphics.LoadModel(Asset(GameAssets.TempleFile(t)), options);
                loaded = (model, TempleWalls.Of(model), watch.Elapsed.TotalSeconds);
                _temples[t] = loaded;
                _templeLoadSeconds = loaded.Seconds;
            }
            catch (Exception e) when (e is IOException or InvalidDataException or VrException or ArgumentException)
            {
                _errors.Add($"temple {t.Code()}: {e.Message}");
                return;
            }
        }
        ModelInstance instance = loaded.Model.CreateInstance();
        if (loaded.Model.FindAnimation("SacredFlame") >= 0)
        {
            instance.Animation.Play("SacredFlame");
        }
        _levelParts.Add(instance);
    }

    /// <inheritdoc />
    public override (Temple Temple, Walls Walls)? TakeTempleWalls()
    {
        foreach ((Temple t, var loaded) in _temples)
        {
            if (_wallsTaken.Add(t))
            {
                return (t, loaded.Walls);
            }
        }
        return null;
    }

    /// <inheritdoc />
    protected override void OnEnvironment()
    {
        // The forest: the fog is complete where the trees stop being drawn, so that nothing
        // pops; a brighter ambient (light scattered under the canopy) keeps trunks in the shade
        // from reading black. The temples: the renderer's default light, the level's fog.
        SceneEnvironment e = Environment;
        var look = (_inTemple, e.SkyZenith, e.FogColour);
        if (_lookSent == look)
        {
            return;
        }
        _lookSent = look;
        Vector3 sky = _inTemple ? TempleSkyAmbient : ForestSkyAmbient;
        Vector3 ground = _inTemple ? TempleGroundAmbient : ForestGroundAmbient;
        Vr.Scene.Lighting = new SceneLighting
        {
            LightDirection = new Vector3(0.55f, -0.8f, 0.45f),
            LightColor = new Color4(2.3f, 2.2f, 2.0f),
            LightIntensity = 1f,
            AmbientColor = new Color4(sky.X, sky.Y, sky.Z),
            AmbientGroundColor = new Color4(ground.X, ground.Y, ground.Z),
            Exposure = 0.9f,
        };
        Vr.Scene.Fog = _inTemple
            ? new Fog { Color = new Color4(e.FogColour.X, e.FogColour.Y, e.FogColour.Z), Start = e.FogStart, End = e.FogEnd, MaxAmount = e.FogMax }
            : new Fog { Color = new Color4(e.FogColour.X, e.FogColour.Y, e.FogColour.Z), Start = _quality.FogStart, End = _quality.TreeDistance, MaxAmount = 1f };
        Vr.Scene.Sky = new SkySettings { Zenith = e.SkyZenith, SunDisc = true };
    }

    private Fitted? FittedOf(ThingKind kind) => kind.IsAvian ? _avian : _animals.TryGetValue(kind.Species, out Fitted f) ? f : null;

    private static Matrix4x4 WorldOf(Fitted f, Placement p)
        // The models face +Z; the game's heading 0 faces -Z.
        => Matrix4x4.CreateTranslation(-f.Anchor) * Matrix4x4.CreateScale(f.Scale) * Matrix4x4.CreateRotationY(p.Heading + MathF.PI) * Matrix4x4.CreateTranslation(p.Position);

    /// <inheritdoc />
    protected override void OnSpawned(uint id, Thing thing)
    {
        if (FittedOf(thing.Kind) is Fitted f)
        {
            _instances[id] = f.Model.CreateInstance(WorldOf(f, thing.Placement));
        }
    }

    /// <inheritdoc />
    protected override void OnPlaced(uint id, Thing thing)
    {
        if (_instances.TryGetValue(id, out ModelInstance i) && FittedOf(thing.Kind) is Fitted f)
        {
            i.World = WorldOf(f, thing.Placement);
        }
    }

    /// <inheritdoc />
    protected override void OnAnimation(uint id, Thing thing, Animation? before)
    {
        // Only a change of clip matters (the wing phase and the like are the clip's own).
        if (before is Animation b && b.Kind == thing.Animation.Value.Kind)
        {
            return;
        }
        string clip = thing.Animation.Value.Kind switch
        {
            AnimationKind.Idle or AnimationKind.Turn => "idle",
            AnimationKind.Walk => "walk",
            AnimationKind.Hop => "run",
            AnimationKind.Held => "static",
            _ => "fly",
        };
        if (_instances.TryGetValue(id, out ModelInstance i))
        {
            if (i.Model.FindAnimation(clip) >= 0)
            {
                i.Animation.Play(clip, AnimationLoopMode.Loop, 1f, id % 7 * 0.37f);
            }
            else
            {
                i.Animation.Stop();
            }
        }
    }

    /// <inheritdoc />
    protected override void OnHighlight(uint id, Thing thing)
    {
        if (_instances.TryGetValue(id, out ModelInstance i))
        {
            i.Highlight = thing.Highlight switch
            {
                Highlight.InReach => new Vector3(0.5f, 0.45f, 0f),
                Highlight.Ready => new Vector3(0f, 0.6f, 0.1f),
                _ => Vector3.Zero,
            };
        }
    }

    /// <inheritdoc />
    protected override void OnVisible(uint id, Thing thing)
    {
        if (_instances.TryGetValue(id, out ModelInstance i))
        {
            i.Visible = thing.Visible;
        }
    }

    /// <inheritdoc />
    protected override void OnRemoved(uint id, Thing thing)
    {
        if (_instances.Remove(id, out ModelInstance i))
        {
            i.Dispose();
        }
    }

    /// <inheritdoc />
    public override IEnumerable<string> SummaryLines
    {
        get
        {
            var lines = new List<string> { string.Create(CultureInfo.InvariantCulture, $"models read and sent in {_loadSeconds:0.0} s (C#: glTF reading and texture decoding; the library uploads them paced)") };
            if (_templeLoadSeconds is double s)
            {
                lines.Add(string.Create(CultureInfo.InvariantCulture, $"the temple was read, decoded and handed over in {s:0.0} s while the transport's white held (under the library's loading display)"));
            }
            if (_simplified.Count > 0)
            {
                lines.Add(string.Create(CultureInfo.InvariantCulture, $"details simplified at load for beyond {_quality.DetailLod:0} m (triangles): {string.Join(", ", _simplified.Select(x => $"{x.Name} {x.Before} -> {x.After}"))}"));
            }
            lines.AddRange(_errors.Select(e => "visuals error: " + e));
            return lines;
        }
    }
}
