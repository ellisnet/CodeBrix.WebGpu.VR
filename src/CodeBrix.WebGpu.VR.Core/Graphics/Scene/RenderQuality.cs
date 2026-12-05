namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Quality and cost settings of the native renderer (<see cref="Scene.Quality"/>), changeable at any time.</summary>
public sealed class RenderQuality
{
    /// <summary>Instances whose bounds are farther than this (metres) are not drawn. Keep it within the fog's end. Default 160.</summary>
    public float DrawDistance { get; set; } = 160f;

    /// <summary>Animated instances farther than this (metres) stand still in their rest pose (their clips' time still runs). Default 60.</summary>
    public float AnimationDistance { get; set; } = 60f;

    /// <summary>Multiplies every level-of-detail switch distance (below 1: the cheaper level sooner). Default 1.</summary>
    public float LodDistanceScale { get; set; } = 1f;

    /// <summary>Use normal maps (off saves a texture read per pixel). Default true.</summary>
    public bool NormalMaps { get; set; } = true;

    /// <summary>Specular highlights on models. Default true.</summary>
    public bool Specular { get; set; } = true;

    /// <summary>Draw opaque model parts depth-first, then shaded once (worth it inside temples, not in the forest). Default false.</summary>
    public bool DepthPrepass { get; set; }

    /// <summary>Instances outside both eyes' views are not drawn (off only for measuring). Default true.</summary>
    public bool FrustumCulling { get; set; } = true;

    /// <summary>
    /// Blended double-sided model parts are drawn in two passes, back faces then front faces (their own far side shows
    /// correctly through them), or with false in one pass with both faces (half the draws; the faces of one part then
    /// blend in triangle order). Default true.
    /// </summary>
    public bool TwoPassDoubleSided { get; set; } = true;

    /// <summary>
    /// Blended model parts are sorted far to near by where their current pose puts them, or with false by their rest pose
    /// (cheaper with many animated blended parts; a moving part may then sort wrongly). Default true.
    /// </summary>
    public bool SortBlendedByCurrentPose { get; set; } = true;

    /// <summary>Mask the parts of each eye image the lenses never show (nothing is shaded there). Default true.</summary>
    public bool HiddenAreaMask { get; set; } = true;
}
