using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>
/// An ENVIRONMENT of the native scene: a radiance cube, its diffuse irradiance and its GGX-prefiltered reflections,
/// baked on the GPU from an equirectangular panorama (<see cref="GraphicsContext.CreateEnvironment(string, EnvironmentOptions)"/>)
/// or an analytic sky (<see cref="GraphicsContext.CreateProceduralSky"/>). Use it as the image-based light
/// (<see cref="SceneLighting.Environment"/>), as a skybox (<see cref="SkySettings.Environment"/>) or as the water's
/// reflection (<see cref="Scene.WaterReflectionEnvironment"/>).
/// </summary>
/// <remarks>
/// It is baked when the command that makes it is applied: about 40 ms of GPU work for a 1024 x 512 panorama at the
/// default sizes on the development GPU, so a frame may be missed then - make environments at the start.
/// </remarks>
public sealed class EnvironmentMap : GraphicsResource
{
    private readonly EnvironmentOptions options;
    private bool baked;
    private int size;
    private int irradianceSize;
    private int prefilteredSize;
    private int prefilteredMipLevels;

    internal EnvironmentMap(VrSession session, ulong handle, EnvironmentOptions options, bool procedural)
        : base(session, handle, options?.Label)
    {
        this.options = options ?? EnvironmentOptions.Default;
        IsProcedural = procedural;
    }

    /// <summary>The face size of the radiance cube: as baked once the environment is ready, before that as asked for (rounded up to a power of two).</summary>
    public int Size => Read() ? size : (int)System.Numerics.BitOperations.RoundUpToPowerOf2((uint)System.Math.Clamp(options.CubeSize, 16, 4096));

    /// <summary>The face size of the irradiance cube (as <see cref="Size"/>: baked or asked for).</summary>
    public int IrradianceSize => Read() ? irradianceSize : options.IrradianceSize;

    /// <summary>The face size of the prefiltered cube's first mip (as <see cref="Size"/>: baked or asked for; 0 asked: half the cube, at most 256).</summary>
    public int PrefilteredSize => Read() ? prefilteredSize : options.PrefilteredSize > 0 ? options.PrefilteredSize : System.Math.Min(Size / 2, 256);

    /// <summary>The prefiltered cube's mip levels (as <see cref="Size"/>: baked or asked for).</summary>
    public int PrefilteredMipLevels => Read() ? prefilteredMipLevels : options.PrefilteredMipLevels;

    /// <summary>True for an analytic sky.</summary>
    public bool IsProcedural { get; }

    /// <summary>True once the native side has baked it (the frame after the command that makes it).</summary>
    public bool IsReady => Read();

    private unsafe bool Read()
    {
        if (baked)
        {
            return true;
        }

        if (IsDisposed)
        {
            return false;
        }

        NEnvironmentInfo n = new NEnvironmentInfo { Size = (uint)sizeof(NEnvironmentInfo) };
        int status = NativeMethods.cbhmd_environment_info(Session.Native, Handle, &n);
        if (status != 0)
        {
            return false;
        }

        size = (int)n.CubeSize;
        irradianceSize = (int)n.IrradianceSize;
        prefilteredSize = (int)n.PrefilteredSize;
        prefilteredMipLevels = (int)n.PrefilteredMipLevels;
        baked = true;
        return true;
    }
}
