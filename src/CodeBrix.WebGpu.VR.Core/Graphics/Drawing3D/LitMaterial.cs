using System.Numerics;
using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// The surface of a mesh: a base colour, an optional base-colour texture, Blinn-Phong specular settings, whether both
/// faces are drawn, an alpha mode and a texture-coordinate transform. Made by
/// <see cref="GraphicsContext.CreateMaterial(Color4, GpuTexture, bool, string, SamplerDescription)"/>.
/// </summary>
/// <remarks>
/// Every setter is a command (it reaches the native scene between two frames, together with the other changes of its
/// <see cref="VrSession.Batch"/>); reading a property returns the value set. Lit by the scene's key light and ambient
/// colour (<see cref="Scene.Lighting"/>) and fogged by <see cref="Scene.Fog"/>.
/// </remarks>
public sealed class LitMaterial : GraphicsResource
{
    private Color4 baseColor;
    private float shininess = 32f;
    private float specularStrength = 0.25f;
    private bool unlit;
    private MaterialAlphaMode alphaMode;
    private float alphaCutoff = 0.5f;
    private Matrix3x2 textureTransform = Matrix3x2.Identity;

    internal LitMaterial(VrSession session, Color4 baseColor, GpuTexture texture, bool doubleSided, string label, SamplerDescription sampler)
        : base(session, 0, label)
    {
        this.baseColor = baseColor;
        BaseColorTexture = texture;
        DoubleSided = doubleSided;
        Sampler = sampler;
    }

    private LitMaterial(VrSession session, ulong handle, LitMaterial description)
        : base(session, handle, description.Label)
    {
        baseColor = description.baseColor;
        BaseColorTexture = description.BaseColorTexture;
        DoubleSided = description.DoubleSided;
        Sampler = description.Sampler;
    }

    /// <summary>Makes the native material from a description (internal: the factory's creation step).</summary>
    internal static unsafe LitMaterial Create(VrSession session, Color4 baseColor, GpuTexture texture, bool doubleSided, string label, SamplerDescription sampler)
    {
        LitMaterial description = new LitMaterial(null, baseColor, texture, doubleSided, label, sampler);
        NLitMaterial n = description.ToNative();
        NativeCall.Check(NativeMethods.cbhmd_material_create(session.Native, &n, out ulong handle), "Creating a material");
        return new LitMaterial(session, handle, description);
    }

    /// <summary>The base-colour texture, or null.</summary>
    public GpuTexture BaseColorTexture { get; }

    /// <summary>The sampler given at creation, or null (linear filtering, repeating).</summary>
    public SamplerDescription Sampler { get; }

    /// <summary>True to draw back faces too (with flipped normals); false culls them.</summary>
    public bool DoubleSided { get; }

    /// <summary>The base colour (multiplies the texture and the vertex colour); alpha below 1 blends.</summary>
    public Color4 BaseColor
    {
        get => baseColor;
        set => Change(() => baseColor = value);
    }

    /// <summary>The specular exponent. Default 32.</summary>
    public float Shininess
    {
        get => shininess;
        set => Change(() => shininess = value);
    }

    /// <summary>The specular strength, 0 for matte. Default 0.25.</summary>
    public float SpecularStrength
    {
        get => specularStrength;
        set => Change(() => specularStrength = value);
    }

    /// <summary>True to ignore lighting and fog (the colour is shown as is). Default false.</summary>
    public bool Unlit
    {
        get => unlit;
        set => Change(() => unlit = value);
    }

    /// <summary>How alpha is treated. Default <see cref="MaterialAlphaMode.Auto" /> (blend when the base colour's alpha is below 1).</summary>
    public MaterialAlphaMode AlphaMode
    {
        get => alphaMode;
        set => Change(() => alphaMode = value);
    }

    /// <summary>The alpha below which <see cref="MaterialAlphaMode.Mask" /> discards a fragment. Default 0.5.</summary>
    public float AlphaCutoff
    {
        get => alphaCutoff;
        set => Change(() => alphaCutoff = value);
    }

    /// <summary>
    /// Transforms the texture coordinate before the base-colour texture is sampled (<c>Vector2.Transform(uv, m)</c>;
    /// for example a glTF KHR_texture_transform). Default identity.
    /// </summary>
    public Matrix3x2 TextureTransform
    {
        get => textureTransform;
        set => Change(() => textureTransform = value);
    }

    /// <summary>True when the material is alpha-blended (<see cref="MaterialAlphaMode.Blend" />, or <see cref="MaterialAlphaMode.Auto" /> with a base-colour alpha below 1).</summary>
    public bool IsTranslucent => alphaMode == MaterialAlphaMode.Blend || (alphaMode == MaterialAlphaMode.Auto && baseColor.A < 0.999f);

    private unsafe void Change(System.Action set)
    {
        ThrowIfDisposed();
        set();
        NLitMaterial n = ToNative();
        NativeCall.Check(NativeMethods.cbhmd_material_update(Session.Native, Handle, &n), "Changing a material");
    }

    private unsafe NLitMaterial ToNative()
    {
        NLitMaterial n = new NLitMaterial
        {
            Size = (uint)sizeof(NLitMaterial),
            BaseColorTexture = BaseColorTexture?.Handle ?? 0,
            BaseColor = new NVec4 { X = baseColor.R, Y = baseColor.G, Z = baseColor.B, W = baseColor.A },
            Shininess = shininess,
            SpecularStrength = specularStrength,
            AlphaCutoff = alphaCutoff,
            AlphaMode = (uint)alphaMode,
            TextureTransform = NMat3x2.From(textureTransform),
            Unlit = Interop.Native.Flag(unlit),
            DoubleSided = Interop.Native.Flag(DoubleSided),
            HasSampler = Interop.Native.Flag(Sampler != null),
        };
        if (Sampler != null)
        {
            n.Sampler = new NSampler
            {
                AddressU = (uint)(Sampler.AddressModeU ?? Sampler.AddressMode),
                AddressV = (uint)(Sampler.AddressModeV ?? Sampler.AddressMode),
                MagFilter = (uint)Sampler.MagFilter,
                MinFilter = (uint)Sampler.MinFilter,
                MipmapFilter = (uint)Sampler.MipmapFilter,
                MaxAnisotropy = Sampler.MaxAnisotropy,
            };
        }

        return n;
    }
}
