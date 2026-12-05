using CodeBrix.WebGpu.VR.Interop;

namespace CodeBrix.WebGpu.VR.Graphics;

/// <summary>Glow layers and particle systems.</summary>
public sealed partial class GraphicsContext
{
    /// <summary>Creates a glow layer: in the scene (empty and visible) from now on until disposed.</summary>
    /// <returns>The glow layer.</returns>
    public GlowLayer CreateGlowLayer()
    {
        ThrowIfClosed();
        NativeCall.Check(NativeMethods.cbhmd_glow_layer_create(Session.Native, GlowLayer.DefaultCapacity, (uint)GlowBlend.Additive, 0, 0f, 0f, out ulong handle), "Creating a glow layer");
        return new GlowLayer(Session, handle, GlowLayer.DefaultCapacity);
    }

    /// <summary>
    /// Creates a GPU particle system with the default emitter and settings: in the scene from now on until disposed,
    /// simulated once per frame by the native side.
    /// </summary>
    /// <param name="options">The options, or null for the defaults.</param>
    /// <returns>The particle system.</returns>
    /// <exception cref="System.ArgumentOutOfRangeException">The capacity is outside 1 to <see cref="ParticleSystem.MaxCapacity" />.</exception>
    public unsafe ParticleSystem CreateParticleSystem(ParticleSystemOptions options = null)
    {
        ThrowIfClosed();
        options ??= new ParticleSystemOptions();
        ParticleSystem.CheckCapacity(options.Capacity);
        NParticleOptions n = new NParticleOptions
        {
            Size = (uint)sizeof(NParticleOptions),
            Capacity = (uint)options.Capacity,
            Seed = options.Seed,
            Blend = (uint)options.Blend,
            MaxStep = options.MaxStep,
        };
        ulong handle;
        using (Session.Batch())
        {
            NativeCall.Check(NativeMethods.cbhmd_particles_create(Session.Native, &n, out handle), "Creating a particle system");
            ParticleSystem system = new ParticleSystem(Session, handle, options);
            system.SendInitial();
            return system;
        }
    }
}
