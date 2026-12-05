using System.Runtime.InteropServices;

namespace CodeBrix.WebGpu.VR.Interop;

/// <summary>
/// The session functions of the native library's C interface (ABI 1.0 and later), declared with source-generated marshalling (the graphics and text functions of ABI 1.1 are in the other parts of this partial class).
/// The numbers in the comments are the functions' numbers in the C header's function list (codebrix_hmd.h).
/// </summary>
/// <remarks>
/// <para>
/// Every function but <see cref="cbhmd_abi_version"/> returns a status (<see cref="VrStatus"/>); after an error,
/// <see cref="cbhmd_last_error"/> on the SAME thread gives the reason (see <see cref="NativeCall"/>). The session is
/// passed as a <see cref="SessionSafeHandle"/>: the marshaller adds a reference for the duration of each call, so a
/// session can never be closed under a running call, and a call on a closed session throws
/// <see cref="System.ObjectDisposedException"/> before it reaches native code.
/// </para>
/// <para>
/// The library is found by <see cref="NativeLibraryLoader"/>; every public entry point calls
/// <see cref="NativeLibraryLoader.EnsureLoaded"/> first.
/// </para>
/// </remarks>
internal static unsafe partial class NativeMethods
{
    /// <summary>The library name the resolver answers for.</summary>
    internal const string Library = "codebrix_hmd";

    // ---- Library (#1-5) ----

    [LibraryImport(Library)]
    internal static partial uint cbhmd_abi_version();

    [LibraryImport(Library)]
    internal static partial int cbhmd_build_info(byte* buf, uint cap, uint* len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_last_error(byte* buf, uint cap, uint* len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_profile_validate(byte* json, uint len, byte* summary, uint cap, uint* summaryLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_log_level_set(uint level);

    // ---- Sessions (#6-14) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_session_open(NSessionOptions* options, byte* profileJson, uint len, out SessionSafeHandle session);

    [LibraryImport(Library)]
    internal static partial int cbhmd_session_open_headless(NHeadlessOptions* options, byte* profileJson, uint len, out SessionSafeHandle session);

    /// <summary>Takes the raw pointer: only <see cref="SessionSafeHandle.ReleaseHandle"/> calls it.</summary>
    [LibraryImport(Library)]
    internal static partial int cbhmd_session_close(nint session);

    /// <summary>#8a: ends the session without freeing it, so its closing events stay readable (ABI 1.7).</summary>
    [LibraryImport(Library)]
    internal static partial int cbhmd_session_end(SessionSafeHandle s);

    [LibraryImport(Library)]
    internal static partial int cbhmd_session_state(SessionSafeHandle s, uint* state, byte* reason, uint cap, uint* len);

    [LibraryImport(Library)]
    internal static partial int cbhmd_session_info(SessionSafeHandle s, NSessionInfo* info);

    [LibraryImport(Library)]
    internal static partial int cbhmd_settings_get(SessionSafeHandle s, NRuntimeSettings* settings);

    [LibraryImport(Library)]
    internal static partial int cbhmd_settings_set(SessionSafeHandle s, NRuntimeSettings* settings);

    [LibraryImport(Library)]
    internal static partial int cbhmd_destroy(SessionSafeHandle s, ulong handle);

    [LibraryImport(Library)]
    internal static partial int cbhmd_resource_status(SessionSafeHandle s, ulong handle, uint* status);

    // ---- Frames, events, statistics (#15-19) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_frame_wait(SessionSafeHandle s, ulong afterFrame, uint timeoutMs, NFrame* frame);

    [LibraryImport(Library)]
    internal static partial int cbhmd_frame_latest(SessionSafeHandle s, NFrame* frame);

    [LibraryImport(Library)]
    internal static partial int cbhmd_events_poll(SessionSafeHandle s, NEvent* buf, uint cap, uint* count);

    [LibraryImport(Library)]
    internal static partial int cbhmd_statistics_get(SessionSafeHandle s, NStatistics* stats);

    [LibraryImport(Library)]
    internal static partial int cbhmd_capture_eyes(SessionSafeHandle s, uint which, byte* output, ulong cap, uint* width, uint* height);

    // ---- Batches (#20-21) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_batch_begin(SessionSafeHandle s);

    [LibraryImport(Library)]
    internal static partial int cbhmd_batch_commit(SessionSafeHandle s);

    // ---- Play space and locomotion (#22-27) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_playspace_set(SessionSafeHandle s, float yaw, NVec3 offset);

    [LibraryImport(Library)]
    internal static partial int cbhmd_playspace_place_head(SessionSafeHandle s, float worldX, float worldZ, float heading);

    [LibraryImport(Library)]
    internal static partial int cbhmd_recentre(SessionSafeHandle s);

    [LibraryImport(Library)]
    internal static partial int cbhmd_eye_height_set(SessionSafeHandle s, float calibratedEyeHeight);

    /// <summary>#25a (ABI 1.8): the play space's altitude alone.</summary>
    [LibraryImport(Library)]
    internal static partial int cbhmd_playspace_altitude_set(SessionSafeHandle s, float altitude);

    [LibraryImport(Library)]
    internal static partial int cbhmd_locomotion_set(SessionSafeHandle s, NLocomotion* locomotion);

    [LibraryImport(Library)]
    internal static partial int cbhmd_walk_area_set(SessionSafeHandle s, NWalkArea* area, NVec3* colliders, byte* gridBits);

    // ---- Controllers, activation, menu (#28-32) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_controllers_realign(SessionSafeHandle s);

    [LibraryImport(Library)]
    internal static partial int cbhmd_activation_set(SessionSafeHandle s, NActivation* activation);

    [LibraryImport(Library)]
    internal static partial int cbhmd_menu_set(
        SessionSafeHandle s, NMenuEntry* entries, uint count, byte* labelPool, uint poolLen, byte* title, uint titleLen,
        byte* hint, uint hintLen);

    [LibraryImport(Library)]
    internal static partial int cbhmd_menu_enabled_set(SessionSafeHandle s, byte enabled);

    [LibraryImport(Library)]
    internal static partial int cbhmd_menu_close(SessionSafeHandle s);

    // ---- Panels (#96-99) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_create(SessionSafeHandle s, NPanelPlacement* placement, ulong* handle);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_place(SessionSafeHandle s, ulong panel, NPanelPlacement* placement);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_visible_set(SessionSafeHandle s, ulong panel, byte visible);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_pixels_set(
        SessionSafeHandle s, ulong panel, uint width, uint height, NPixelRect* dirty, byte* rgba, ulong len, uint stride);

    [LibraryImport(Library)]
    internal static partial int cbhmd_panel_pixels_stereo_set(
        SessionSafeHandle s, ulong panel, uint width, uint height, NPixelRect* leftDirty, byte* left, ulong leftLen,
        NPixelRect* rightDirty, byte* right, ulong rightLen, uint stride);

    // ---- Headless (#122) ----

    [LibraryImport(Library)]
    internal static partial int cbhmd_headless_step(SessionSafeHandle s, NScriptedFrame* frame, NFrame* output);
}
