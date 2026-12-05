/*
 * smoke-test.c - loads libcodebrix_hmd.so with dlopen and exercises its C interface.
 *
 *   smoke-test LIBRARY EXPECTED_ABI_VERSION EXPECTED_WGPU_VERSION EXPECTED_BUILD_STAMP
 *
 * linux/container-gate.sh compiles it (with crates/codebrix-hmd/include/codebrix_hmd.h, whose
 * _Static_asserts pin the struct layouts) in the pinned manylinux base image and runs it against
 * the STAGED, stripped file (exit 0 = every check passed). It checks that the library loads,
 * that every function of the header resolves, that the ABI version is the expected one, that the
 * build information is one line naming the crate, the wgpu version, the target, the release
 * profile and this build's stamp, and that a HEADLESS session without a GPU (no device, no GPU:
 * it runs on the glibc 2.28 base image) opens, steps three frames, applies a batch, takes a
 * panel picture, lifts the play space to an altitude (ABI 1.8) and reports it in the next frame,
 * takes scene and effect commands, answers a ray cast, takes a 2D drawing (created,
 * its clock set and published, a malformed description refused, attached to a panel), answers a
 * geometry request, reports an error with its text, and closes.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "codebrix_hmd.h"

typedef uint32_t (*abi_version_fn)(void);
typedef int32_t (*text_fn)(uint8_t *, uint32_t, uint32_t *);
typedef int32_t (*open_headless_fn)(const CbhmdHeadlessOptions *, const uint8_t *, uint32_t, CbhmdSession **);
typedef int32_t (*close_fn)(CbhmdSession *);
typedef int32_t (*step_fn)(CbhmdSession *, const CbhmdScriptedFrame *, CbhmdFrame *);
typedef int32_t (*session_fn)(CbhmdSession *);
typedef int32_t (*eye_height_fn)(CbhmdSession *, float);
typedef int32_t (*playspace_fn)(CbhmdSession *, float, CbhmdVec3);
typedef int32_t (*panel_create_fn)(CbhmdSession *, const CbhmdPanelPlacement *, CbhmdHandle *);
typedef int32_t (*font_info_fn)(CbhmdHandle, CbhmdFontInfo *, uint8_t *, uint32_t, uint32_t *);
typedef int32_t (*mesh_create_fn)(CbhmdSession *, const void *, uint32_t, const uint32_t *, uint32_t, CbhmdHandle *);
typedef int32_t (*material_create_fn)(CbhmdSession *, const CbhmdLitMaterial *, CbhmdHandle *);
typedef int32_t (*instance_mesh_fn)(CbhmdSession *, CbhmdHandle, CbhmdHandle, CbhmdMat4, uint32_t, CbhmdHandle *);
typedef int32_t (*lighting_fn)(CbhmdSession *, const CbhmdLighting *);
typedef int32_t (*panel_text_fn)(CbhmdSession *, CbhmdHandle, const CbhmdTextPanel *, const uint8_t *, uint32_t);
typedef int32_t (*paragraph_fn)(CbhmdHandle, const uint8_t *, uint32_t, float, const CbhmdParagraphOptions *, CbhmdParagraphGlyph *,
                                uint32_t, CbhmdParagraphLine *, uint32_t, CbhmdParagraphInfo *);
typedef int32_t (*local_lights_fn)(CbhmdSession *, const CbhmdLocalLight *, uint32_t);
typedef int32_t (*particles_create_fn)(CbhmdSession *, const CbhmdParticleOptions *, CbhmdHandle *);
typedef int32_t (*ray_cast_fn)(CbhmdSession *, CbhmdVec3, CbhmdVec3, uint32_t, CbhmdRayHit *);
typedef int32_t (*drawing_create_fn)(CbhmdSession *, CbhmdHandle *);
typedef int32_t (*drawing_scene_fn)(CbhmdSession *, CbhmdHandle, const uint8_t *, uint64_t, const CbhmdHandle *, uint32_t);
typedef int32_t (*drawing_clock_fn)(CbhmdSession *, CbhmdHandle, const CbhmdDrawingClock *);
typedef int32_t (*drawing_clock_read_fn)(CbhmdSession *, CbhmdHandle, CbhmdDrawingClockState *);
typedef int32_t (*drawing_attach_fn)(CbhmdSession *, CbhmdHandle, const CbhmdDrawingAttach *, const uint8_t *, uint32_t, const float *, uint32_t,
    const uint8_t *, uint64_t);
typedef int32_t (*service_fn)(const uint8_t *, uint32_t, uint8_t *, uint32_t, uint32_t *);
typedef int32_t (*loading_begin_fn)(CbhmdSession *, const CbhmdLoadingOptions *);
typedef int32_t (*loading_end_fn)(CbhmdSession *, uint32_t);
typedef int32_t (*loading_state_fn)(CbhmdSession *, CbhmdLoadingState *);
typedef int32_t (*interface_font_fn)(CbhmdSession *, CbhmdHandle);
typedef int32_t (*font_axes_fn)(CbhmdHandle, CbhmdFontAxis *, uint32_t, uint32_t *);
typedef int32_t (*stereo_state_fn)(CbhmdSession *, CbhmdHandle, CbhmdStereoState *);
typedef int32_t (*panel_pixels_stereo_fn)(CbhmdSession *, CbhmdHandle, uint32_t, uint32_t, const CbhmdPixelRect *, const uint8_t *, uint64_t,
                                          const CbhmdPixelRect *, const uint8_t *, uint64_t, uint32_t);
typedef int32_t (*panel_pixels_fn)(CbhmdSession *, CbhmdHandle, uint32_t, uint32_t, const CbhmdPixelRect *,
                                   const uint8_t *, uint64_t, uint32_t);

/* Every function the header declares (they must all resolve). */
static const char *const FUNCTIONS[] = {
    "cbhmd_abi_version", "cbhmd_activation_set", "cbhmd_animated_texture_create",
    "cbhmd_animated_texture_loop_set", "cbhmd_anim_command", "cbhmd_anim_player_set",
    "cbhmd_anim_states_read", "cbhmd_batch_begin", "cbhmd_batch_commit", "cbhmd_bloom_set",
    "cbhmd_build_info", "cbhmd_capture_eyes", "cbhmd_controllers_realign", "cbhmd_destroy",
    "cbhmd_drawing_clock_read", "cbhmd_drawing_clock_set", "cbhmd_drawing_create", "cbhmd_drawing_debug_counts", "cbhmd_drawing_font_create",
    "cbhmd_drawing_live_release", "cbhmd_drawing_live_set", "cbhmd_drawing_live_write",
    "cbhmd_drawing_ownership_map", "cbhmd_drawing_render", "cbhmd_drawing_resource_release",
    "cbhmd_drawing_resource_set", "cbhmd_drawing_scene_set", "cbhmd_drawing_text",
    "cbhmd_effect_state_read", "cbhmd_environment_create", "cbhmd_environment_create_procedural",
    "cbhmd_environment_info", "cbhmd_events_poll", "cbhmd_eye_height_set", "cbhmd_fade_set", "cbhmd_fog_set",
    "cbhmd_font_axes", "cbhmd_font_create", "cbhmd_font_glyph_outline", "cbhmd_font_glyphs", "cbhmd_font_info",
    "cbhmd_font_metrics", "cbhmd_frame_latest", "cbhmd_detail_from_edges", "cbhmd_frame_wait", "cbhmd_geometry", "cbhmd_glow_layer_create",
    "cbhmd_glow_layer_options_set", "cbhmd_glow_layer_set", "cbhmd_ground_create", "cbhmd_ground_use",
    "cbhmd_headless_step", "cbhmd_interface_font_set", "cbhmd_instance_anchor_set", "cbhmd_instance_bounds_read",
    "cbhmd_instance_create_mesh", "cbhmd_instance_create_model", "cbhmd_instance_flags_set",
    "cbhmd_instance_look_set", "cbhmd_instance_material_set", "cbhmd_instance_morph_weights_set",
    "cbhmd_instance_node_visibility_set", "cbhmd_instance_pose_override_set", "cbhmd_instance_pose_read",
    "cbhmd_instance_world_set", "cbhmd_last_error", "cbhmd_lighting_set", "cbhmd_loading_begin", "cbhmd_loading_end",
    "cbhmd_loading_state", "cbhmd_local_lights_set", "cbhmd_lottie_warnings",
    "cbhmd_locomotion_set", "cbhmd_lod_create", "cbhmd_lod_state_read", "cbhmd_lod_update",
    "cbhmd_log_level_set", "cbhmd_material_create", "cbhmd_material_update", "cbhmd_menu_close",
    "cbhmd_menu_enabled_set", "cbhmd_menu_set", "cbhmd_mesh_create", "cbhmd_model_create",
    "cbhmd_model_material_texture_set", "cbhmd_model_material_texture_transform_set",
    "cbhmd_model_set_create", "cbhmd_panel_create", "cbhmd_panel_drawing_attach", "cbhmd_panel_pixels_set", "cbhmd_panel_pixels_stereo_set", "cbhmd_panel_place", "cbhmd_panel_stereo_state",
    "cbhmd_panel_sprites_set", "cbhmd_panel_text_set", "cbhmd_panel_texture_set", "cbhmd_panel_visible_set",
    "cbhmd_particles_burst", "cbhmd_particles_configure", "cbhmd_particles_create", "cbhmd_particles_reset",
    "cbhmd_playspace_altitude_set", "cbhmd_playspace_place_head", "cbhmd_playspace_set", "cbhmd_profile_validate", "cbhmd_quality_set",
    "cbhmd_ray_cast", "cbhmd_recentre", "cbhmd_resource_status", "cbhmd_session_close", "cbhmd_session_end", "cbhmd_session_info",
    "cbhmd_session_open", "cbhmd_session_open_headless", "cbhmd_session_state", "cbhmd_settings_get",
    "cbhmd_settings_set", "cbhmd_shadows_set", "cbhmd_sky_set", "cbhmd_svg_info", "cbhmd_svg_part_bounds", "cbhmd_statistics_get",
    "cbhmd_text_paragraph", "cbhmd_text_shape", "cbhmd_text_texture_create", "cbhmd_texture_create",
    "cbhmd_texture_update", "cbhmd_tone_mapping_set", "cbhmd_vignette_set", "cbhmd_walk_area_set",
    "cbhmd_water_mask_create", "cbhmd_water_reflection_environment_set", "cbhmd_water_surface_create",
    "cbhmd_water_surface_update", "cbhmd_wave_field_configure", "cbhmd_wave_field_create",
    "cbhmd_wave_field_disturb", "cbhmd_wave_field_reset",
};

static int failures = 0;
static int checks = 0;

static void check(int ok, const char *what) {
    checks++;
    if (ok) {
        printf("ok: %s\n", what);
    } else {
        printf("FAIL: %s\n", what);
        failures++;
    }
}

int main(int argc, char **argv) {
    if (argc != 5) {
        fprintf(stderr, "usage: %s LIBRARY ABI_VERSION WGPU_VERSION BUILD_STAMP\n", argv[0]);
        return 2;
    }
    const char *path = argv[1];
    unsigned long want_abi = strtoul(argv[2], NULL, 10);
    char want_wgpu[64], want_stamp[128];
    snprintf(want_wgpu, sizeof want_wgpu, "; wgpu %s;", argv[3]);
    snprintf(want_stamp, sizeof want_stamp, "; build %s", argv[4]);

    void *lib = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) {
        printf("FAIL: dlopen %s: %s\n", path, dlerror());
        return 1;
    }
    check(1, "dlopen (RTLD_NOW: every symbol the library needs resolves)");

    int resolved = 1;
    for (size_t i = 0; i < sizeof FUNCTIONS / sizeof FUNCTIONS[0]; i++) {
        if (dlsym(lib, FUNCTIONS[i]) == NULL) {
            printf("FAIL: dlsym %s\n", FUNCTIONS[i]);
            resolved = 0;
        }
    }
    check(resolved, "every function of codebrix_hmd.h resolves");
    if (!resolved) {
        printf("%d checks, %d failed\n", checks, failures);
        return 1;
    }
    abi_version_fn abi_version = (abi_version_fn)dlsym(lib, "cbhmd_abi_version");
    text_fn build_info = (text_fn)dlsym(lib, "cbhmd_build_info");
    text_fn last_error = (text_fn)dlsym(lib, "cbhmd_last_error");
    open_headless_fn open_headless = (open_headless_fn)dlsym(lib, "cbhmd_session_open_headless");
    close_fn session_close = (close_fn)dlsym(lib, "cbhmd_session_close");
    close_fn session_end = (close_fn)dlsym(lib, "cbhmd_session_end");
    step_fn step = (step_fn)dlsym(lib, "cbhmd_headless_step");
    session_fn batch_begin = (session_fn)dlsym(lib, "cbhmd_batch_begin");
    session_fn batch_commit = (session_fn)dlsym(lib, "cbhmd_batch_commit");
    eye_height_fn eye_height = (eye_height_fn)dlsym(lib, "cbhmd_eye_height_set");
    eye_height_fn altitude_set = (eye_height_fn)dlsym(lib, "cbhmd_playspace_altitude_set");
    playspace_fn playspace = (playspace_fn)dlsym(lib, "cbhmd_playspace_set");
    panel_create_fn panel_create = (panel_create_fn)dlsym(lib, "cbhmd_panel_create");
    panel_pixels_fn panel_pixels = (panel_pixels_fn)dlsym(lib, "cbhmd_panel_pixels_set");
    font_info_fn font_info = (font_info_fn)dlsym(lib, "cbhmd_font_info");
    mesh_create_fn mesh_create = (mesh_create_fn)dlsym(lib, "cbhmd_mesh_create");
    material_create_fn material_create = (material_create_fn)dlsym(lib, "cbhmd_material_create");
    instance_mesh_fn instance_mesh = (instance_mesh_fn)dlsym(lib, "cbhmd_instance_create_mesh");
    lighting_fn lighting_set = (lighting_fn)dlsym(lib, "cbhmd_lighting_set");
    local_lights_fn local_lights = (local_lights_fn)dlsym(lib, "cbhmd_local_lights_set");
    particles_create_fn particles_create = (particles_create_fn)dlsym(lib, "cbhmd_particles_create");
    ray_cast_fn ray_cast = (ray_cast_fn)dlsym(lib, "cbhmd_ray_cast");
    panel_text_fn panel_text = (panel_text_fn)dlsym(lib, "cbhmd_panel_text_set");
    paragraph_fn paragraph = (paragraph_fn)dlsym(lib, "cbhmd_text_paragraph");
    drawing_create_fn drawing_create = (drawing_create_fn)dlsym(lib, "cbhmd_drawing_create");
    drawing_scene_fn drawing_scene = (drawing_scene_fn)dlsym(lib, "cbhmd_drawing_scene_set");
    drawing_clock_fn drawing_clock = (drawing_clock_fn)dlsym(lib, "cbhmd_drawing_clock_set");
    drawing_clock_read_fn drawing_clock_read = (drawing_clock_read_fn)dlsym(lib, "cbhmd_drawing_clock_read");
    drawing_attach_fn drawing_attach = (drawing_attach_fn)dlsym(lib, "cbhmd_panel_drawing_attach");
    service_fn geometry = (service_fn)dlsym(lib, "cbhmd_geometry");

    uint32_t abi = abi_version();
    printf("abi version: %u (%u.%u)\n", (unsigned)abi, (unsigned)(abi >> 16), (unsigned)(abi & 0xffff));
    check(abi == want_abi, "cbhmd_abi_version() is the expected ABI version");
    check(abi == CBHMD_ABI_VERSION, "and the header's");

    uint8_t info[512];
    uint32_t len = 0;
    check(build_info(info, sizeof info - 1, &len) == CBHMD_OK, "cbhmd_build_info() succeeds");
    info[len < sizeof info ? len : sizeof info - 1] = 0;
    printf("build info : %s\n", (const char *)info);
    check(strncmp((const char *)info, "codebrix-hmd ", 13) == 0, "names the crate");
    check(strstr((const char *)info, want_wgpu) != NULL, "names the expected wgpu version");
    check(strstr((const char *)info, "; target x86_64-unknown-linux-gnu;") != NULL, "names the target");
    check(strstr((const char *)info, "; profile release;") != NULL, "names the release profile");
    size_t stamp_len = strlen(want_stamp);
    check(len >= stamp_len && strcmp((const char *)info + len - stamp_len, want_stamp) == 0, "ends with this build's stamp");
    check(strchr((const char *)info, '\n') == NULL, "is one line");
    uint8_t small[4];
    check(build_info(small, sizeof small, &len) == CBHMD_ERR_BUFFER_TOO_SMALL && len > 4, "a too-small buffer gives the needed length");

    /* A headless session: no device, no GPU, synthetic optics, the built-in synthetic headset. */
    CbhmdHeadlessOptions options;
    memset(&options, 0, sizeof options);
    options.size = sizeof options;
    options.optics = 1;
    CbhmdSession *session = NULL;
    int32_t st = open_headless(&options, NULL, 0, &session);
    check(st == CBHMD_OK && session != NULL, "a headless session without a GPU opens");
    /* ABI 1.6: controllers for their inputs only, and an unknown controller use refused. */
    {
        CbhmdSessionOptions base;
        memset(&base, 0, sizeof base);
        base.size = sizeof base;
        base.msaa = 1;
        base.max_anisotropy = 1;
        base.calibrated_eye_height = 1.6f;
        base.render_scale = 1.0f;
        base.eye_separation_mode = 2;
        base.eye_separation_mm = 63.0f;
        base.controller_use = 1;
        CbhmdHeadlessOptions o2 = options;
        o2.base = &base;
        CbhmdSession *inputs_only = NULL;
        check(open_headless(&o2, NULL, 0, &inputs_only) == CBHMD_OK && inputs_only != NULL, "a session whose controllers give their inputs only opens");
        if (inputs_only != NULL) {
            session_close(inputs_only);
        }
        base.controller_use = 7;
        CbhmdSession *refused = NULL;
        check(open_headless(&o2, NULL, 0, &refused) == CBHMD_ERR_INVALID_ARGUMENT, "an unknown controller use is refused");
    }
    if (session != NULL) {
        CbhmdScriptedFrame scripted;
        memset(&scripted, 0, sizeof scripted);
        scripted.size = sizeof scripted;
        scripted.flags = 1;
        scripted.head_room.orientation.w = 1.0f;
        CbhmdFrame frame;
        memset(&frame, 0, sizeof frame);
        frame.size = sizeof frame;
        int stepped = 1;
        for (int i = 0; i < 3; i++) {
            stepped &= step(session, &scripted, &frame) == CBHMD_OK;
        }
        check(stepped && frame.frame == 3 && (frame.flags & 64) != 0, "three headless steps publish frames 1 to 3");
        CbhmdVec3 offset = {3.0f, 1.25f, -4.0f};
        check(batch_begin(session) == CBHMD_OK && eye_height(session, 1.25f) == CBHMD_OK && playspace(session, 0.5f, offset) == CBHMD_OK &&
                  batch_commit(session) == CBHMD_OK,
              "a batch is accepted");
        step(session, &scripted, &frame);
        check(frame.eye_height > 1.249f && frame.eye_height < 1.251f && frame.playspace_yaw == 0.5f, "the batch is applied in the next frame");
        /* ABI 1.8: the play space's altitude, alone; reported in the frame, the head lifted by it. */
        check(altitude_set(session, 12.5f) == CBHMD_OK, "an altitude is accepted");
        check(altitude_set(session, 0.0f / 0.0f) == CBHMD_ERR_INVALID_ARGUMENT, "an altitude that is not a number is refused");
        step(session, &scripted, &frame);
        check(frame.altitude == 12.5f && frame.head_world.position.y > 13.74f && frame.head_world.position.y < 13.76f &&
                  frame.eye_height > 1.249f && frame.eye_height < 1.251f,
              "the frame reports the altitude and the head is lifted by it");
        CbhmdPanelPlacement placement;
        memset(&placement, 0, sizeof placement);
        placement.size = sizeof placement;
        placement.anchor = 1;
        placement.pose.orientation.w = 1.0f;
        placement.pose.position.z = -1.5f;
        placement.extent.x = 0.4f;
        placement.extent.y = 0.2f;
        CbhmdHandle panel = 0;
        uint8_t pixels[4 * 4 * 4];
        memset(pixels, 200, sizeof pixels);
        check(panel_create(session, &placement, &panel) == CBHMD_OK && (panel >> 56) == 1, "a panel handle");
        check(panel_pixels(session, panel, 4, 4, NULL, pixels, sizeof pixels, 0) == CBHMD_OK, "the panel takes RGBA pixels");
        /* ABI 1.1: the scene and native text (no GPU: the commands are checked and kept). */
        CbhmdFontInfo fi;
        memset(&fi, 0, sizeof fi);
        fi.size = sizeof fi;
        uint8_t family[64];
        check(font_info(1, &fi, family, sizeof family, &len) == CBHMD_OK && len > 0, "handle 1 is the built-in dot font");
        CbhmdParagraphOptions po;
        memset(&po, 0, sizeof po);
        po.size = sizeof po;
        po.width = 100.0f;
        po.max_lines = -1;
        CbhmdParagraphInfo pi;
        memset(&pi, 0, sizeof pi);
        pi.size = sizeof pi;
        check(paragraph(1, (const uint8_t *)"HI", 2, 20.0f, &po, NULL, 0, NULL, 0, &pi) == CBHMD_ERR_INVALID_HANDLE, "the dot font is not shaped");
        CbhmdTextPanel tp;
        memset(&tp, 0, sizeof tp);
        tp.size = sizeof tp;
        tp.font = 1;
        tp.letter_height_px = 14.0f;
        tp.color.x = tp.color.y = tp.color.z = tp.color.w = 1.0f;
        check(panel_text(session, panel, &tp, (const uint8_t *)"HELLO", 5) == CBHMD_OK, "a panel takes native text in the dot font");
        float vertices[3 * 12];
        memset(vertices, 0, sizeof vertices);
        vertices[12] = 1.0f;
        vertices[25] = 1.0f;
        uint32_t indices[3] = {0, 1, 2};
        CbhmdHandle mesh = 0, material = 0, instance = 0;
        check(mesh_create(session, vertices, 3, indices, 3, &mesh) == CBHMD_OK && (mesh >> 56) == 3, "a mesh handle");
        uint32_t bad[3] = {0, 1, 7};
        check(mesh_create(session, vertices, 3, bad, 3, &mesh) == CBHMD_ERR_INVALID_ARGUMENT, "an index beyond the vertices is refused");
        CbhmdLitMaterial lm;
        memset(&lm, 0, sizeof lm);
        lm.size = sizeof lm;
        lm.base_color.x = lm.base_color.w = 1.0f;
        lm.shininess = 32.0f;
        lm.texture_transform.m[0] = lm.texture_transform.m[3] = 1.0f;
        check(material_create(session, &lm, &material) == CBHMD_OK && (material >> 56) == 4, "a material handle");
        CbhmdMat4 world;
        memset(&world, 0, sizeof world);
        world.m[0] = world.m[5] = world.m[10] = world.m[15] = 1.0f;
        check(instance_mesh(session, mesh, material, world, 1, &instance) == CBHMD_OK && (instance >> 56) == 5, "a mesh instance handle");
        CbhmdLighting light;
        memset(&light, 0, sizeof light);
        light.size = sizeof light;
        light.light_direction.y = -1.0f;
        light.light_color.x = light.light_color.y = light.light_color.z = light.light_color.w = 1.0f;
        light.light_intensity = 1.0f;
        light.exposure = 1.0f;
        check(lighting_set(session, &light) == CBHMD_OK, "the lighting is accepted");
        check(step(session, &scripted, &frame) == CBHMD_OK, "and applied");
        /* ABI 1.2: effects (checked and kept without a GPU). */
        CbhmdLocalLight lamp;
        memset(&lamp, 0, sizeof lamp);
        lamp.color.x = lamp.color.y = lamp.color.z = 1.0f;
        lamp.intensity = 5.0f;
        lamp.range = 8.0f;
        check(local_lights(session, &lamp, 1) == CBHMD_OK, "a local light is accepted");
        lamp.range = 0.0f;
        check(local_lights(session, &lamp, 1) == CBHMD_ERR_INVALID_ARGUMENT, "a light without a range is refused");
        CbhmdParticleOptions po2;
        memset(&po2, 0, sizeof po2);
        po2.size = sizeof po2;
        po2.capacity = 256;
        CbhmdHandle particles = 0;
        check(particles_create(session, &po2, &particles) == CBHMD_OK && (particles >> 56) == 13, "a particle system handle");
        CbhmdVec3 origin = {0.0f, 0.0f, 0.0f}, ahead = {0.0f, 0.0f, -1.0f};
        CbhmdRayHit hit;
        memset(&hit, 0, sizeof hit);
        check(ray_cast(session, origin, ahead, 3, &hit) == CBHMD_OK && hit.kind == 0, "a ray cast answers (nothing hit yet)");
        CbhmdHandle drawing = 0;
        check(drawing_create(session, &drawing) == CBHMD_OK && (drawing >> 56) == 17, "a 2D drawing handle");
        const uint8_t junk[8] = {'C', 'B', 'D', 'S', 9, 0, 0, 0};
        check(drawing_scene(session, drawing, junk, sizeof junk, NULL, 0) == CBHMD_ERR_INVALID_ARGUMENT, "a malformed description is refused");
        CbhmdDrawingClock clock;
        memset(&clock, 0, sizeof clock);
        clock.size = sizeof clock;
        clock.mask = 2 | 64;
        clock.duration = 2.0;
        clock.frames_per_second = 30.0;
        clock.playing = 1;
        check(drawing_clock(session, drawing, &clock) == CBHMD_OK, "a playback clock is accepted");
        CbhmdDrawingAttach attach;
        memset(&attach, 0, sizeof attach);
        attach.size = sizeof attach;
        attach.drawing = drawing;
        attach.width = 64;
        attach.height = 32;
        attach.look.include_background = 1;
        attach.look.effects = 1;
        attach.look.opacity = 1.0f;
        attach.second_look = attach.look;
        check(drawing_attach(session, panel, &attach, NULL, 0, NULL, 0, NULL, 0) == CBHMD_OK, "a panel shows the drawing");
        check(step(session, &scripted, &frame) == CBHMD_OK && step(session, &scripted, &frame) == CBHMD_OK, "and frames run");
        CbhmdDrawingClockState cs;
        memset(&cs, 0, sizeof cs);
        cs.size = sizeof cs;
        check(drawing_clock_read(session, drawing, &cs) == CBHMD_OK && (cs.flags & 11) == 11 && cs.time > 0.0, "the clock plays natively and is published");
        /* ABI 1.5: stereo panels (no GPU: the commands are checked and kept). */
        panel_pixels_stereo_fn pixels_stereo = (panel_pixels_stereo_fn)dlsym(lib, "cbhmd_panel_pixels_stereo_set");
        uint8_t right_pixels[4 * 4 * 4];
        memset(right_pixels, 90, sizeof right_pixels);
        CbhmdPixelRect corner = {0, 0, 2, 2};
        check(pixels_stereo(session, panel, 4, 4, NULL, pixels, sizeof pixels, NULL, right_pixels, sizeof right_pixels, 0) == CBHMD_OK &&
                  pixels_stereo(session, panel, 4, 4, NULL, NULL, 0, &corner, right_pixels, 16, 0) == CBHMD_OK,
              "a panel takes a picture per eye, and a change of one eye");
        check(pixels_stereo(session, panel, 4, 4, NULL, NULL, 0, NULL, NULL, 0, 0) == CBHMD_ERR_INVALID_ARGUMENT, "a stereo change with neither eye is refused");
        attach.stereo = 2;
        attach.flags = 2;
        check(drawing_attach(session, panel, &attach, NULL, 0, NULL, 0, NULL, 0) == CBHMD_OK, "a drawing drawn per eye (stereo shift, default separation)");
        attach.stereo = 1;
        attach.right = drawing;
        check(drawing_attach(session, panel, &attach, NULL, 0, NULL, 0, NULL, 0) == CBHMD_ERR_INVALID_ARGUMENT, "a stereo pair of one drawing is refused");
        /* ABI 1.6: the state a stereo shift was drawn with (no GPU: never drawn, frame 0). */
        stereo_state_fn stereo_state = (stereo_state_fn)dlsym(lib, "cbhmd_panel_stereo_state");
        CbhmdStereoState ss;
        memset(&ss, 0, sizeof ss);
        ss.size = sizeof ss;
        check(stereo_state(session, panel, &ss) == CBHMD_OK && ss.frame == 0, "a stereo shift's state answers (not drawn without a GPU)");
        attach.stereo = 0;
        attach.right = 0;
        attach.flags = 0;
        /* Two overlapping squares combined (CBGM version 1, op 3 combine, NaN tolerance, union). */
        uint8_t request[256];
        uint32_t n = 0;
        uint32_t u;
        float f;
        memcpy(request, "CBGM", 4);
        n = 4;
        uint16_t version = 1, op = 3;
        memcpy(request + n, &version, 2);
        memcpy(request + n + 2, &op, 2);
        n += 4;
        double tolerance = 0.0 / 0.0;
        memcpy(request + n, &tolerance, 8);
        n += 8;
        u = 2; memcpy(request + n, &u, 4); n += 4;
        for (int k = 0; k < 2; k++) {
            float x = (float)k * 5.0f;
            const float corners[6] = {x + 10.0f, 0.0f, x + 10.0f, 10.0f, x, 10.0f};
            u = 0; memcpy(request + n, &u, 4); n += 4;          /* fill rule */
            u = 1; memcpy(request + n, &u, 4); n += 4;          /* one contour */
            memcpy(request + n, &x, 4); n += 4;
            f = 0.0f; memcpy(request + n, &f, 4); n += 4;
            request[n++] = 1;                                   /* closed */
            u = 3; memcpy(request + n, &u, 4); n += 4;          /* three lines */
            for (int c = 0; c < 3; c++) {
                request[n++] = 0;
                memcpy(request + n, &corners[2 * c], 8);
                n += 8;
            }
        }
        u = 0; memcpy(request + n, &u, 4); n += 4;              /* union */
        uint8_t answer[512];
        uint32_t answer_len = 0;
        check(geometry(request, n, answer, 4, &answer_len) == CBHMD_ERR_BUFFER_TOO_SMALL && answer_len > 16, "a geometry answer says the size it needs");
        check(geometry(request, n, answer, sizeof answer, &answer_len) == CBHMD_OK && memcmp(answer, "CBGM", 4) == 0, "and is answered (two squares combined)");
        /* ABI 1.4: the loading display (no GPU: its phases run, with nothing to warm). */
        loading_begin_fn loading_begin = (loading_begin_fn)dlsym(lib, "cbhmd_loading_begin");
        loading_end_fn loading_end = (loading_end_fn)dlsym(lib, "cbhmd_loading_end");
        loading_state_fn loading_state = (loading_state_fn)dlsym(lib, "cbhmd_loading_state");
        interface_font_fn interface_font = (interface_font_fn)dlsym(lib, "cbhmd_interface_font_set");
        font_axes_fn font_axes = (font_axes_fn)dlsym(lib, "cbhmd_font_axes");
        CbhmdLoadingOptions lo;
        memset(&lo, 0, sizeof lo);
        lo.size = sizeof lo;
        lo.flags = 1 | 2;
        lo.text_color[0] = lo.text_color[1] = lo.text_color[2] = lo.text_color[3] = 255;
        lo.fade_out = 0.1f;
        check(loading_begin(session, &lo) == CBHMD_OK, "the loading display is asked for");
        step(session, &scripted, &frame);
        CbhmdLoadingState ls;
        memset(&ls, 0, sizeof ls);
        ls.size = sizeof ls;
        check(loading_state(session, &ls) == CBHMD_OK && ls.phase == 2 && ls.cover == 1.0f && (frame.flags & 128) != 0, "it is up (loading, covering everything)");
        check(loading_end(session, 1) == CBHMD_OK && loading_end(session, 7) == CBHMD_ERR_INVALID_ARGUMENT, "an end is accepted (a bad mode refused)");
        for (int i = 0; i < 20; i++) {
            step(session, &scripted, &frame);
        }
        check(loading_state(session, &ls) == CBHMD_OK && ls.phase == 0 && ls.completed == 1 && (frame.flags & 128) == 0, "and is gone after its fade-out");
        lo.fade_in = -1.0f;
        check(loading_begin(session, &lo) == CBHMD_ERR_INVALID_ARGUMENT, "a negative fade is refused");
        check(interface_font(session, 1) == CBHMD_OK && interface_font(session, 0) == CBHMD_ERR_INVALID_HANDLE, "the dot font for the library's own text");
        uint32_t axis_count = 7;
        check(font_axes(1, NULL, 0, &axis_count) == CBHMD_OK && axis_count == 0, "the dot font has no variation axes");
        check(eye_height(session, 9.0f) == CBHMD_ERR_INVALID_ARGUMENT, "a bad argument is refused");
        uint8_t why[256];
        check(last_error(why, sizeof why, &len) == CBHMD_OK && len > 0, "with its reason in cbhmd_last_error");
        check(session_end(session) == CBHMD_OK && session_end(session) == CBHMD_OK, "the session ends without being freed (twice: idempotent)");
        check(eye_height(session, 1.6f) != CBHMD_OK, "an ended session refuses commands");
        check(session_close(session) == CBHMD_OK, "the session closes");
    }
    dlclose(lib);
    printf("%d checks, %d failed\n", checks, failures);
    return failures == 0 ? 0 : 1;
}
