using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The functions the C interface added in ABI 1.2: animated and material textures, morph weights, published
/// level-of-detail states, local lights, shadows, environments, bloom, glow layers, particle systems, water, panels
/// showing sprite lists and textures, and ray casts. The numbers are those of the C header's function list.
/// </summary>
internal static unsafe partial class NativeMethods
{
    // ---- Textures, models, instances (#42, #42a, #45, #54, #60) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_animated_texture_create(SessionSafeHandle s, NImageDesc* frame, uint frameCount, byte* pixels, ulong len, float* durations, uint loopMode, out ulong texture);

    [LibraryImport(Library)]
    internal static partial int cbhmd_animated_texture_loop_set(SessionSafeHandle s, ulong texture, uint loopMode, byte restart);

    [LibraryImport(Library)]
    internal static partial int cbhmd_model_material_texture_set(SessionSafeHandle s, ulong model, int material, uint kind, ulong texture);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_morph_weights_set(SessionSafeHandle s, ulong instance, int node, uint firstTarget, float* weights, uint count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_lod_state_read(SessionSafeHandle s, ulong lod, NLodState* state, ulong* frame);

    // ---- Lights, shadows, environments, post (#68-#71a, #78, #95) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_local_lights_set(SessionSafeHandle s, NLocalLight* lights, uint count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_shadows_set(SessionSafeHandle s, NSunShadows* sun, NSpotShadows* spot);

    [LibraryImport(Library)]
    internal static partial int cbhmd_environment_create(SessionSafeHandle s, uint width, uint height, float* rgba32f, NEnvironmentOptions* options, out ulong environment);

    [LibraryImport(Library)]
    internal static partial int cbhmd_environment_create_procedural(SessionSafeHandle s, NProceduralSky* sky, NEnvironmentOptions* options, out ulong environment);

    [LibraryImport(Library)]
    internal static partial int cbhmd_environment_info(SessionSafeHandle s, ulong environment, NEnvironmentInfo* info);

    [LibraryImport(Library)]
    internal static partial int cbhmd_bloom_set(SessionSafeHandle s, byte enabled, float threshold, float softKnee, float intensity, int radius);

    [LibraryImport(Library)]
    internal static partial int cbhmd_water_reflection_environment_set(SessionSafeHandle s, ulong environment);

    // ---- Glow layers and particle systems (#81-#87) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_glow_layer_create(SessionSafeHandle s, uint capacity, uint blend, byte hasNearFade, float nearStart, float nearEnd, out ulong layer);

    [LibraryImport(Library)]
    internal static partial int cbhmd_glow_layer_options_set(SessionSafeHandle s, ulong layer, uint blend, byte hasNearFade, float nearStart, float nearEnd, byte visible);

    [LibraryImport(Library)]
    internal static partial int cbhmd_glow_layer_set(SessionSafeHandle s, ulong layer, NGlow* glows, uint count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_particles_create(SessionSafeHandle s, NParticleOptions* options, out ulong system);

    [LibraryImport(Library)]
    internal static partial int cbhmd_particles_configure(SessionSafeHandle s, ulong system, NParticleSettings* settings, NParticleEmitter* emitters, uint count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_particles_burst(SessionSafeHandle s, ulong system, int emitter, uint count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_particles_reset(SessionSafeHandle s, ulong system);

    [LibraryImport(Library)]
    internal static partial int cbhmd_effect_state_read(SessionSafeHandle s, ulong handle, NEffectState* state, ulong* frame);

    // ---- Water (#88-#94) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_wave_field_create(SessionSafeHandle s, NWaveFieldOptions* options, out ulong field);

    [LibraryImport(Library)]
    internal static partial int cbhmd_wave_field_configure(SessionSafeHandle s, ulong field, uint what, float waveSpeed, float damping, uint edgeKind, uint edgeWidth, float* maskCells, uint maskColumns, uint maskRows);

    [LibraryImport(Library)]
    internal static partial int cbhmd_wave_field_disturb(SessionSafeHandle s, ulong field, NWaveDisturb* disturb);

    [LibraryImport(Library)]
    internal static partial int cbhmd_wave_field_reset(SessionSafeHandle s, ulong field);

    [LibraryImport(Library)]
    internal static partial int cbhmd_water_surface_create(SessionSafeHandle s, NWaterSurface* surface, NGerstner* waves, uint waveCount, out ulong handle);

    [LibraryImport(Library)]
    internal static partial int cbhmd_water_surface_update(SessionSafeHandle s, ulong handle, NWaterSurface* surface, NGerstner* waves, uint waveCount);

    [LibraryImport(Library)]
    internal static partial int cbhmd_water_mask_create(SessionSafeHandle s, byte* coverage, uint columns, uint rows, float threshold, out ulong mask);

    // ---- Panels showing sprite lists and textures (#101, #102) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_sprites_set(SessionSafeHandle s, ulong panel, uint width, uint height, uint blend, NSprite* sprites, uint count, byte* textPool, uint poolLen, uint flags);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_texture_set(SessionSafeHandle s, ulong panel, ulong texture);

    // ---- Ray queries (#104) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_ray_cast(SessionSafeHandle s, NVec3 origin, NVec3 direction, uint targets, NRayHit* hit);
}
