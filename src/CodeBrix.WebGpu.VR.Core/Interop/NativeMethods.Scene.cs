using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The scene functions of the C interface (ABI 1.1): textures, models, instances, levels of detail, animation,
/// meshes and materials, and the scene's look. The numbers are those of the C header's function list.
/// </summary>
internal static unsafe partial class NativeMethods
{
    // ---- Textures (#40, #41) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_texture_create(SessionSafeHandle s, NImageDesc* d, byte* pixels, ulong len, byte* label, uint labelLen, out ulong texture);

    [LibraryImport(Library)]
    internal static partial int cbhmd_texture_update(SessionSafeHandle s, ulong texture, NPixelRect* rect, byte* pixels, ulong len, uint stride);

    // ---- Models (#44, #46) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_model_create(SessionSafeHandle s, byte* cbmd, ulong len, NModelOptions* options, out ulong model);

    [LibraryImport(Library)]
    internal static partial int cbhmd_model_set_create(SessionSafeHandle s, byte* cbmd, ulong len, NModelOptions* options, ulong* models, uint cap, uint* count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_model_material_texture_transform_set(SessionSafeHandle s, ulong model, int material, uint kind, NMat3x2 transform);

    // ---- Instances (#47-53, #55-57, #48a) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_create_model(SessionSafeHandle s, ulong model, NMat4 world, uint flags, out ulong instance);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_create_mesh(SessionSafeHandle s, ulong mesh, ulong material, NMat4 world, uint flags, out ulong instance);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_material_set(SessionSafeHandle s, ulong instance, ulong material);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_world_set(SessionSafeHandle s, ulong instance, NMat4 world);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_look_set(SessionSafeHandle s, ulong instance, NInstanceLook* look);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_flags_set(SessionSafeHandle s, ulong instance, uint flags, uint mask);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_anchor_set(SessionSafeHandle s, ulong instance, uint anchor);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_node_visibility_set(SessionSafeHandle s, ulong instance, int node, byte visible);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_pose_override_set(SessionSafeHandle s, ulong instance, int* nodes, NNodeTransform* locals, uint count, uint mode);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_pose_read(SessionSafeHandle s, ulong instance, NMat4* nodeWorlds, NNodeTransform* nodeLocals, uint cap, uint* nodeCount, ulong* poseVersion, ulong* frame);

    [LibraryImport(Library)]
    internal static partial int cbhmd_instance_bounds_read(SessionSafeHandle s, ulong instance, NVec3* min, NVec3* max);

    // ---- Levels of detail (#58, #59) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_lod_create(SessionSafeHandle s, NMat4 world, ulong* instances, uint* perLevelCounts, float* maxDistances, uint levelCount, float fadeBand, float hysteresis, byte neverCull, out ulong lod);

    [LibraryImport(Library)]
    internal static partial int cbhmd_lod_update(SessionSafeHandle s, ulong lod, NMat4 world, float* maxDistances, uint levelCount, float fadeBand, float hysteresis, byte neverCull);

    // ---- Animation (#61-63) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_anim_command(SessionSafeHandle s, ulong instance, NAnimCommand* command);

    [LibraryImport(Library)]
    internal static partial int cbhmd_anim_player_set(SessionSafeHandle s, ulong instance, float speed, byte paused, uint maxStates);

    [LibraryImport(Library)]
    internal static partial int cbhmd_anim_states_read(SessionSafeHandle s, ulong instance, NAnimState* states, uint cap, uint* count, ulong* frame);

    // ---- Meshes and materials (#64-66) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_mesh_create(SessionSafeHandle s, byte* vertices, uint vertexCount, uint* indices, uint indexCount, out ulong mesh);

    [LibraryImport(Library)]
    internal static partial int cbhmd_material_create(SessionSafeHandle s, NLitMaterial* material, out ulong handle);

    [LibraryImport(Library)]
    internal static partial int cbhmd_material_update(SessionSafeHandle s, ulong material, NLitMaterial* m);

    // ---- The scene's look (#67, #72-77, #79, #80) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_lighting_set(SessionSafeHandle s, NLighting* lighting);

    [LibraryImport(Library)]
    internal static partial int cbhmd_sky_set(SessionSafeHandle s, NSky* sky);

    [LibraryImport(Library)]
    internal static partial int cbhmd_fog_set(SessionSafeHandle s, NFog* fog);

    [LibraryImport(Library)]
    internal static partial int cbhmd_fade_set(SessionSafeHandle s, NVec4 colorAmount);

    [LibraryImport(Library)]
    internal static partial int cbhmd_ground_create(SessionSafeHandle s, NGround* ground, out ulong handle);

    [LibraryImport(Library)]
    internal static partial int cbhmd_ground_use(SessionSafeHandle s, ulong ground);

    [LibraryImport(Library)]
    internal static partial int cbhmd_tone_mapping_set(SessionSafeHandle s, uint op, float exposure, byte hdr);

    [LibraryImport(Library)]
    internal static partial int cbhmd_quality_set(SessionSafeHandle s, NQuality* quality);

    [LibraryImport(Library)]
    internal static partial int cbhmd_vignette_set(SessionSafeHandle s, float strength);
}
