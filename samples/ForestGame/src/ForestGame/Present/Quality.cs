using System;
using System.Globalization;

namespace ForestGame.Present;

/// <summary>
/// The visual quality of the model visuals: what the forest and the temples draw, chosen so that
/// the eye rendering holds the 90 Hz budget on the development GPU (Intel UHD 770). The defaults
/// are the settings the game ships with; <c>--quality key=value,...</c> changes single values for
/// experiments (the keys are the field names in snake case, as the Rust game's).
/// </summary>
public sealed record Quality
{
    /// <summary>Anisotropic filtering of every texture (1: off).</summary>
    public int Anisotropy { get; init; } = 2;

    /// <summary>Trees farther than this are not drawn, metres; the fog is complete there.</summary>
    public float TreeDistance { get; init; } = 35f;

    /// <summary>Where the forest's fog begins, metres.</summary>
    public float FogStart { get; init; } = 10f;

    /// <summary>Trees switch to their distant model beyond this, metres.</summary>
    public float LodSwitch { get; init; } = 15f;

    /// <summary>Trees beyond this stand still (no wind), metres.</summary>
    public float AnimationDistance { get; init; } = 40f;

    /// <summary>Boulders, logs and stumps beyond this are not drawn, metres.</summary>
    public float DetailDistance { get; init; } = 30f;

    /// <summary>Ferns beyond this are not drawn, metres.</summary>
    public float FernDistance { get; init; } = 15f;

    /// <summary>The share of the forest's ferns drawn (0 to 1).</summary>
    public float FernShare { get; init; } = 0.4f;

    /// <summary>Boulders, logs and stumps beyond this draw a copy simplified at load, metres (0: the full model at every distance).</summary>
    public float DetailLod { get; init; } = 8f;

    /// <summary>The simplified copies' cell size, metres.</summary>
    public float DetailCell { get; init; } = 0.12f;

    /// <summary>A second ground material in patches (moss and leaf litter).</summary>
    public bool GroundPatches { get; init; }

    /// <summary>The largest texture side of the trees, pixels.</summary>
    public int TreeTexture { get; init; } = 2048;

    /// <summary>The largest texture side of the ground, details and animals, pixels.</summary>
    public int SmallTexture { get; init; } = 1024;

    /// <summary>The largest texture side of the temples, pixels.</summary>
    public int TempleTexture { get; init; } = 1024;

    /// <summary>Normal maps in the forest.</summary>
    public bool NormalMaps { get; init; }

    /// <summary>Specular highlights in the forest.</summary>
    public bool Specular { get; init; }

    /// <summary>Normal maps in the temple.</summary>
    public bool TempleNormalMaps { get; init; }

    /// <summary>Specular highlights in the temple.</summary>
    public bool TempleSpecular { get; init; }

    /// <summary>Mask the parts of the eye images the lenses never show.</summary>
    public bool Mask { get; init; } = true;

    /// <summary>A depth pre-pass in the forest.</summary>
    public bool DepthPrepass { get; init; }

    /// <summary>A depth pre-pass in the temple.</summary>
    public bool TempleDepthPrepass { get; init; }

    /// <summary>
    /// Simplify the temple's geometry at load by vertex clustering in cells of this many metres
    /// (0: the geometry as modelled; the files are never changed). Off by default, because it
    /// changes how the temples look.
    /// </summary>
    public float TempleSimplify { get; init; }

    /// <summary>
    /// A copy with single values changed: <c>key=value</c> pairs separated by commas (booleans as
    /// 0 or 1, true or false, on or off).
    /// </summary>
    /// <param name="spec">The pairs.</param>
    /// <returns>The changed quality.</returns>
    /// <exception cref="FormatException">A pair is not key=value, a key is unknown or a value is not of its kind.</exception>
    public Quality With(string spec)
    {
        Quality q = this;
        foreach (string raw in (spec ?? string.Empty).Split(','))
        {
            string pair = raw.Trim();
            if (pair.Length == 0)
            {
                continue;
            }
            int eq = pair.IndexOf('=');
            if (eq < 0)
            {
                throw new FormatException($"--quality: '{pair}' is not key=value");
            }
            string key = pair[..eq].Trim();
            string value = pair[(eq + 1)..].Trim();
            float Number()
            {
                if (!float.TryParse(value, NumberStyles.Float, CultureInfo.InvariantCulture, out float n))
                {
                    throw new FormatException($"--quality: {key} needs a number");
                }
                return n;
            }
            bool Flag() => value switch
            {
                "1" or "true" or "on" => true,
                "0" or "false" or "off" => false,
                _ => throw new FormatException($"--quality: {key} needs 0 or 1"),
            };
            q = key switch
            {
                "anisotropy" => q with { Anisotropy = (int)Math.Clamp(Number(), 1f, 16f) },
                "tree_distance" => q with { TreeDistance = Number() },
                "fog_start" => q with { FogStart = Number() },
                "lod_switch" => q with { LodSwitch = Number() },
                "animation_distance" => q with { AnimationDistance = Number() },
                "detail_distance" => q with { DetailDistance = Number() },
                "fern_distance" => q with { FernDistance = Number() },
                "fern_share" => q with { FernShare = Math.Clamp(Number(), 0f, 1f) },
                "detail_lod" => q with { DetailLod = Number() },
                "detail_cell" => q with { DetailCell = Number() },
                "ground_patches" => q with { GroundPatches = Flag() },
                "tree_texture" => q with { TreeTexture = (int)Number() },
                "small_texture" => q with { SmallTexture = (int)Number() },
                "temple_texture" => q with { TempleTexture = (int)Number() },
                "normal_maps" => q with { NormalMaps = Flag() },
                "specular" => q with { Specular = Flag() },
                "temple_normal_maps" => q with { TempleNormalMaps = Flag() },
                "temple_specular" => q with { TempleSpecular = Flag() },
                "mask" => q with { Mask = Flag() },
                "depth_prepass" => q with { DepthPrepass = Flag() },
                "temple_depth_prepass" => q with { TempleDepthPrepass = Flag() },
                "temple_simplify" => q with { TempleSimplify = Math.Max(Number(), 0f) },
                _ => throw new FormatException($"--quality: unknown key '{key}'"),
            };
        }
        return q;
    }

    /// <summary>One line for the start-up output.</summary>
    /// <returns>The line.</returns>
    public string Describe()
    {
        static string On(bool b) => b ? "on" : "off";
        string simplify = TempleSimplify > 0f ? string.Create(CultureInfo.InvariantCulture, $", temple simplified at load ({TempleSimplify * 100f:0} cm cells)") : string.Empty;
        return string.Create(CultureInfo.InvariantCulture,
            $"anisotropy {Anisotropy}, trees drawn to {TreeDistance:0} m (fog {FogStart:0}-{TreeDistance:0} m, distant models beyond {LodSwitch:0} m, wind to {AnimationDistance:0} m), boulders/logs/stumps to {DetailDistance:0} m, ferns to {FernDistance:0} m ({FernShare * 100f:0} %), ground {(GroundPatches ? "two materials" : "one material")}, textures: trees {TreeTexture}, ground/details/animals {SmallTexture}, temple {TempleTexture}; forest normal maps {On(NormalMaps)} specular {On(Specular)}; temple normal maps {On(TempleNormalMaps)} specular {On(TempleSpecular)}{simplify}; lens mask {On(Mask)}");
    }
}
