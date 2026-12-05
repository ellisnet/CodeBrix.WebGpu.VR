namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>The curve high colour values are compressed with (source A's values; the numbers cross the native interface).</summary>
public enum ToneMapOperator
{
    /// <summary>Stephen Hill's fit of the ACES reference rendering.</summary>
    AcesFitted = 0,

    /// <summary>Khronos PBR Neutral.</summary>
    KhronosPbrNeutral = 1,

    /// <summary>Reinhard, c / (1 + c) per channel.</summary>
    Reinhard = 2,

    /// <summary>Krzysztof Narkowicz's single-curve ACES approximation: the filmic curve the models were tuned with. The VR default.</summary>
    AcesNarkowicz = 3,

    /// <summary>No compression: values are clamped to 0..1.</summary>
    Clamp = 4,
}

/// <summary>
/// How the scene's colours are tone mapped (<see cref="Scene.ToneMapping"/>; source A's <c>ToneMapper</c> settings).
/// Every operator is drawn. The eye images are 8-bit sRGB: models, the ground and the sky go through the curve after
/// their exposure (lit meshes never do, as in source A's mesh renderer). With <see cref="Hdr"/> (or bloom) the scene is
/// drawn into a half-float target first and a tone pass maps all of it (about +0.8 ms for both eyes on the development
/// GPU).
/// </summary>
public sealed class ToneMapping
{
    /// <summary>The curve. Default <see cref="ToneMapOperator.AcesNarkowicz"/>.</summary>
    public ToneMapOperator Operator { get; set; } = ToneMapOperator.AcesNarkowicz;

    /// <summary>Multiplies the lighting's exposure. Default 1.</summary>
    public float Exposure { get; set; } = 1f;

    /// <summary>Render through a high-dynamic-range intermediate (the HDR path; bloom turns it on too). Default false.</summary>
    public bool Hdr { get; set; }
}
