/*
 * codebrix_hmd.h - the C interface of libcodebrix_hmd.so, the native library of
 * CodeBrix.WebGpu.VR (headset, cameras, controllers, tracking and rendering through WebGPU).
 *
 * ABI VERSION 1.8 (1.0: the session, frames, events, play space, controllers, menu and picture
 * panels; 1.1 adds the scene: fonts and text, textures, meshes and materials, models,
 * instances, levels of detail, animation, lighting, sky, fog, fade, ground, quality, text panels;
 * 1.2 adds animated textures, material textures, morph weights, published level-of-detail
 * states, local and extra directional lights, shadows, environments and image-based light,
 * skyboxes, the HDR path and its tone operators, bloom, glow layers, particle systems, water,
 * sprite lists and textures on panels, ray casts, and the multiview run-time setting; 1.3 adds
 * 2D DRAWINGS: drawing fonts and resources, drawings committed as CBDS descriptions with native
 * clocks, panels showing them (with a wipe between two), their statistics, and the synchronous 2D
 * services - text, geometry, renders to pixels or masks, ownership maps; 1.4 adds the LOADING
 * DISPLAY - a calm field shown while the application loads at full speed, with readiness and
 * warming so that the world's first frame does not stall - the application's font for the
 * library's own text, font variations and a font's axes, and the per-stage GPU times; 1.5 adds
 * STEREO PANELS - a different picture per eye on one panel, so that what it shows has depth in
 * front of or behind its surface: two pictures (#99a), a pair of drawings, or one drawing drawn
 * per eye with its layers' parallax as depth (#103's grown struct) - and the application's font
 * in the session options, so the first frame is drawn in it; 1.6 adds the CONTROLLER USE of the
 * session options - controllers aligned by a menu tap with their ghosts always shown, or their
 * inputs only with no alignment at all - the stereo shift's largest-disparity setting and the
 * state a stereo shift was drawn with, #103b; 1.7 adds ending a session without freeing it,
 * #8a, so the events of its close-down stay readable; 1.8 adds the play space's ALTITUDE, #25a -
 * the height of its floor above the world floor, set apart from everything else that moves the
 * play space and reported in CbhmdFrame).
 * The exact set of symbols the library exports is
 * hmd-native-tools/specs/expected-exports.txt; the build's gate fails if the shipped file exports
 * anything more or less, and compiles this header (its _Static_asserts pin every struct's size
 * and the offsets that matter). The managed side (CodeBrix.WebGpu.VR.Core) declares the same
 * structs and checks the same numbers in a test. Numbers in comments: [#n] is the function's
 * number in the library's function list (the native sources and the managed declarations use
 * the same numbers).
 *
 * RULES
 *  - Every function returns a status (CBHMD_OK = 0, CBHMD_TIMEOUT = 1, errors negative) except
 *    cbhmd_abi_version. After an error, cbhmd_last_error gives a UTF-8 explanation for the
 *    CALLING thread. No panic and no C++ exception crosses the interface (a caught panic is
 *    CBHMD_ERR_INTERNAL).
 *  - Strings in: UTF-8, pointer + length, not NUL-terminated. Strings out: copied into the
 *    caller's buffer (buf, cap, len_out); too small = CBHMD_ERR_BUFFER_TOO_SMALL with the needed
 *    length in *len_out.
 *  - Structs whose layout may grow start with `size`: set it to sizeof(the struct) as you know
 *    it. The library reads only that many bytes of an input struct (the rest count as zero)
 *    and writes at most that many of an output struct, so a newer library accepts callers built
 *    against an older header of the same major version.
 *  - Input pointers are read during the call only; data the library keeps is copied before
 *    the call returns. Nothing the library allocates is handed out, except the session (freed
 *    by cbhmd_session_close).
 *  - The library NEVER calls back into the application, from any thread.
 *  - Every function that changes the scene, a resource or a setting is a COMMAND: it validates
 *    what it can at once and returns that status; the frame loop applies it between frames.
 *    Commands of one thread keep their order. cbhmd_batch_begin / cbhmd_batch_commit bracket an
 *    atomic batch (nesting counts; the outermost commit publishes it); a batch is always applied
 *    whole, in one frame. Outside a bracket each command is a batch of its own.
 *  - The way back: one CbhmdFrame per display frame (cbhmd_frame_wait / cbhmd_frame_latest), the
 *    event queue (cbhmd_events_poll, at most 4096 waiting) and the statistics block.
 *  - Handles (CbhmdHandle, 64 bits): bits 56-63 the kind (1 panel, 2 texture, 3 mesh, 4
 *    material, 5 mesh instance, 6 model, 7 model instance, 8 level of detail, 9 ground, 10 font,
 *    11 environment, 12 glow layer, 13 particle system, 14 wave field, 15 water surface,
 *    16 water mask, 17 2D drawing, 18 drawing font; animated textures are textures),
 *    32-55 a generation, 0-31 a slot; 0 = none. Handle 1 is the built-in dot font. Fonts and
 *    drawing fonts are process-wide (no session; destroy one with cbhmd_destroy(NULL, font)).
 *    A creating call returns the handle at once (usable in the same batch);
 *    a destroyed handle is invalid at once (CBHMD_ERR_INVALID_HANDLE ever after).
 *  - Calls on one session from several threads at once are allowed; do not use a session after
 *    cbhmd_session_close.
 *
 * CONVENTIONS
 *  Right-handed axes: +X right (east), +Y up, -Z forward (north). Metres, radians, seconds.
 *  Headings positive to the LEFT (counter-clockwise seen from above), 0 = -Z. Time: seconds
 *  since the session opened (headless: simulated, exactly one frame period a step). ROOM
 *  coordinates: the tracking origin is where the head was at the last recentre, its height
 *  included (the eyes are at about y = 0 there); WORLD = the play space applied to room.
 *  CbhmdPose = unit quaternion (x, y, z, w) + position. RGBA8 pictures: sRGB-encoded colour,
 *  STRAIGHT alpha, rows top first, pixel (0, 0) the top-left corner seen from the front.
 *
 * SPDX-License-Identifier: Apache-2.0
 */
#ifndef CODEBRIX_HMD_H
#define CODEBRIX_HMD_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The ABI version this header describes: (major << 16) | minor = 1.8. A caller refuses a
   library whose major differs or whose minor is lower than its own. */
#define CBHMD_ABI_MAJOR 1u
#define CBHMD_ABI_MINOR 8u
#define CBHMD_ABI_VERSION ((CBHMD_ABI_MAJOR << 16) | CBHMD_ABI_MINOR)

/* Status codes. */
#define CBHMD_OK 0
#define CBHMD_TIMEOUT 1
#define CBHMD_ERR_INVALID_ARGUMENT (-1)
#define CBHMD_ERR_INVALID_HANDLE (-2)
#define CBHMD_ERR_WRONG_STATE (-3)
#define CBHMD_ERR_NOT_FOUND (-4)
#define CBHMD_ERR_DEVICE (-5)          /* headset, cameras, controllers, display */
#define CBHMD_ERR_PROFILE (-6)
#define CBHMD_ERR_GPU (-7)
#define CBHMD_ERR_UNSUPPORTED (-8)
#define CBHMD_ERR_BUFFER_TOO_SMALL (-9)
#define CBHMD_ERR_ABI_MISMATCH (-10)
#define CBHMD_ERR_QUEUE_FULL (-11)     /* headless: step the session to apply what is queued */
#define CBHMD_ERR_INTERNAL (-12)

typedef uint64_t CbhmdHandle;
typedef struct CbhmdSession CbhmdSession; /* opaque */

typedef struct { float x, y; } CbhmdVec2;
typedef struct { float x, y, z; } CbhmdVec3;
typedef struct { float x, y, z, w; } CbhmdVec4; /* also quaternions (x, y, z, w) */
typedef struct { CbhmdVec4 orientation; CbhmdVec3 position; } CbhmdPose; /* 28 bytes */
typedef struct { uint32_t x, y, width, height; } CbhmdPixelRect;

/* Enumerations: anchor 0 world, 1 head, 2 left hand, 3 right hand, 4 follow gaze; hand 0 left,
   1 right; hand status 0 absent, 1 calibrating, 2 parked, 3 ready; session state 0 starting,
   1 running, 2 stopping, 3 failed, 4 closed. */

/* [#6] How a live session opens (input; 144 bytes, 136 before ABI 1.6, 128 before 1.5, 120 before 1.4). */
typedef struct {
  uint32_t size;
  uint32_t render_scale_mode;   /* 0 fixed (render_scale), 1 dynamic (dyn_*) */
  float render_scale;           /* eye texture size relative to the panel half, 0.25..2 */
  float dyn_min, dyn_max, dyn_start, dyn_target_ms; /* dynamic: range, start, GPU ms to hold */
  uint8_t reproject, recentre_on_put_on, position_tracking, controllers; /* reproject: the lens
                                   correction re-aims the picture with the newest head orientation
                                   just before presenting; recentre_on_put_on: recentre when the wear
                                   sensor reports the headset put on; position_tracking: the cameras
                                   track the head's position (else orientation only); controllers:
                                   use the motion controllers */
  uint8_t controller_positions, tap_heading_from_cameras, ghost_controllers, hold_to_straighten;
                                /* tap_heading_from_cameras: at an accepted menu tap, the controller's
                                   heading is taken from the camera measurement that judged the tap */
  uint8_t straighten_on_return;
  uint8_t multiview;            /* both eyes in ONE pass: 0 automatic (measured policy), 1 off, 2 on
                                   (a frame with water or on the HDR path is drawn in two passes) */
  uint8_t msaa;                 /* the scene's multisampling: 1 or 4 */
  uint8_t max_anisotropy;       /* textures' anisotropic filtering: 1 (off) to 16 */
  uint32_t distortion;          /* lens correction: 0 per pixel, 1 mesh */
  float late_latch_ms;          /* late latching: the lens correction is submitted, with the newest
                                   head orientation, this long before the frame's vblank; 0 = off */
  uint32_t eye_separation_mode; /* 0 follow the lenses' dial, 1 calibration, 2 fixed */
  float eye_separation_mm;      /* fixed: 50..80 */
  float calibrated_eye_height;  /* metres above the world floor at every recentre, 0.5..2.5 */
  uint32_t display_width, display_height; /* 0 = the profile's native mode */
  float display_hz;             /* 0 = the mode's highest (or the profile's) */
  uint64_t queue_bytes;         /* command queue capacity; 0 = 64 MiB */
  const uint8_t *output_folder; /* logs and recordings; length 0 = the per-user captures folder */
  uint32_t output_folder_len;
  uint32_t pad1;
  const uint8_t *record_name;   /* length 0 = no recording */
  uint32_t record_name_len;
  float record_minutes;         /* camera frames for the first N minutes; 0 or less: all */
  uint32_t record_room_every;   /* keep one room frame set in N (0 none, 1 all) */
  uint32_t pad2;
  const struct CbhmdLoadingOptions *loading_at_start; /* ABI 1.4: open with the loading display up
                                   (its first frame is the complete field); NULL = no */
  CbhmdHandle interface_font;   /* ABI 1.5: the font of the library's own text (plate, hints, menu, the
                                   loading line) from the FIRST frame (a font of cbhmd_font_create);
                                   0 = the built-in dot font until cbhmd_interface_font_set */
  uint32_t controller_use;      /* ABI 1.6: what the application uses the controllers for (one choice: "no
                                   alignment necessary, or alignment required and ghost controllers shown"):
                                   0 TRACKED (default): parked until a menu tap; with position tracking on their
                                   LEDs are tracked, the taps judged by the cameras and the parked controllers'
                                   ghosts ALWAYS drawn; 1 INPUTS ONLY: buttons, sticks, trackpad, trigger from the
                                   moment they connect - no pose, nothing parked or drawn, no REALIGN.
                                   (controller_positions and ghost_controllers above are not read since 1.6.) */
  uint32_t pad3;
} CbhmdSessionOptions;

/* [#7] How a headless session opens (input; 40 bytes). */
typedef struct {
  uint32_t size;
  uint8_t gpu;                  /* render offscreen on a GPU; 0: no GPU (logic only) */
  uint8_t gpu_timing;
  uint8_t pad[2];
  uint32_t eye_width, eye_height; /* 0 = the profile's panel half */
  float render_scale;           /* fixed; 0 = 0.7 */
  float frame_rate;             /* simulated Hz; 0 = 90 */
  uint32_t optics;              /* 0 the profile's calibration (inline, or stored in the captures
                                   folder), 1 synthetic (tests on machines without one) */
  uint32_t pad2;
  const CbhmdSessionOptions *base; /* NULL = the defaults */
} CbhmdHeadlessOptions;

/* [#10] (output; 288 bytes). Names NUL-padded UTF-8. */
typedef struct {
  uint32_t size;
  uint8_t headset_name[64];
  uint8_t profile_name[64];
  uint8_t gpu_name[128];        /* empty when unknown */
  uint32_t display_width, display_height;
  float display_hz;
  uint32_t eye_texture_width, eye_texture_height; /* 0 x 0 before the first rendered frame */
  uint8_t multiview;            /* the last frame drew both eyes in one pass */
  uint8_t headless, pad[2];
  uint32_t abi_version;
} CbhmdSessionInfo;

/* [#11, #12] (input and output; 52 bytes). While a session runs only the eye separation,
   recentre_on_put_on and multiview may change (others: CBHMD_ERR_UNSUPPORTED). */
typedef struct {
  uint32_t size;
  uint32_t eye_separation_mode;
  float eye_separation_mm;
  uint32_t render_scale_mode;
  float render_scale;
  float dyn_min, dyn_max, dyn_start, dyn_target_ms;
  float late_latch_ms;
  uint32_t distortion;
  uint8_t reproject, recentre_on_put_on, hold_to_straighten, straighten_on_return;
  uint8_t multiview;            /* 0 automatic, 1 off, 2 on (as CbhmdSessionOptions.multiview) */
  uint8_t pad[3];
} CbhmdRuntimeSettings;

/* One controller in a frame (100 bytes). */
typedef struct {
  uint32_t status;              /* hand status */
  uint32_t flags;               /* 1 pose valid, 2 position tracked, 4 silent, 8 trackpad touched */
  CbhmdPose pose_room, pose_world; /* parked: its parking place; ready: the hand */
  float trigger, grip;          /* 0..1 */
  CbhmdVec2 thumbstick, trackpad; /* -1..1; thumbstick x right, y forward */
  uint32_t buttons;             /* bit 0 Menu, 1 System, 2 Grip, 3 ThumbstickClick, 4 TrackpadClick,
                                   5 TrackpadTouch, 6 Pairing */
  float menu_hold_progress;     /* 0..1 while held past a tap, else -1 */
  int32_t battery_percent;      /* -1 unknown */
} CbhmdHand;

/* [#15, #16, #122] One frame's snapshot (output; 360 bytes, 352 before ABI 1.8: a caller's
   352-byte struct gets everything but the altitude). */
typedef struct {
  uint32_t size;
  uint32_t flags;               /* 1 head position tracked, 2 worn, 4 menu open, 8 realigning,
                                   16 volume-up held, 32 volume-down held (both reserved: never set by
                                   this library; volume presses arrive as events 9 and 10),
                                   64 headless, 128 the loading display is up (ABI 1.4) */
  uint64_t frame;               /* 1 for the first */
  double time;
  float dt;                     /* seconds since the previous frame, at most 0.1 */
  float render_scale;
  CbhmdPose head_room, head_world; /* for the frame's photon time; world after its locomotion */
  CbhmdHand hands[2];
  float lens_separation_mm;     /* NaN until the dial reports */
  float eye_separation_mm;
  float playspace_yaw;
  CbhmdVec3 playspace_offset;   /* x, z: where the room origin is in the world; y: the calibrated eye
                                   height above the play space's floor (the altitude is apart) */
  float eye_height;
  CbhmdVec3 loco_moved;         /* this frame's locomotion: world metres */
  float loco_turned;            /* radians (a snap turn) */
  float loco_speed_fraction;    /* 0..1 */
  int32_t menu_highlighted;     /* entry id, or INT32_MIN when the menu is closed */
  uint32_t events_pending;
  uint32_t render_width, render_height; /* the previous frame's viewport per eye (0: none) */
  float altitude;               /* ABI 1.8: the play space's floor above the world floor, metres (0 on the
                                   ground): world = rotate(yaw) * room + playspace_offset + (0, altitude, 0) */
  uint32_t pad;
} CbhmdFrame;

/* [#17] (output; 312 bytes). Kinds: 1 Recentred, 2 Aligned, 3 AlignFailed, 4 TapRefused,
   5 Straightened, 6 StraightenedOnReturn, 7 PutOn, 8 TakenOff, 9 VolumeUp, 10 VolumeDown,
   11 ControllerNotice, 12 ControllerConnected, 13 ControllerLost, 14 HeadPositionLost,
   15 HeadPositionRegained, 16 MenuOpened, 17 MenuMoved (i0 id), 18 MenuClosed, 19 MenuChosen
   (i0 id), 20 RealignStarted, 21 RealignFinished, 22 ClipFinished, 23 ResourceReady (handle),
   24 ResourceFailed, 25 DrawingCue, 26 GraphicsError, 27 Log (i0 level), 28 Stopping,
   29 LoadingReady (ABI 1.4: everything asked for is ready and warmed, the display fades out; i0 the
   models, f0 seconds since the begin), 30 LoadingEnded (the display is gone). */
typedef struct {
  uint32_t kind;
  int32_t hand;                 /* 0 left, 1 right, -1 none */
  CbhmdHandle handle;
  uint64_t frame;
  double time;
  int32_t i0, i1;
  float f0, f1;                 /* Straightened*: f0 = radians turned */
  uint32_t text_len;            /* UTF-8, at most 255 bytes (cut with "...") */
  uint8_t text[256];
  uint32_t pad;
} CbhmdEvent;

/* [#18] (output; 272 bytes; 248 before ABI 1.4, 216 before 1.3). Times in milliseconds. */
typedef struct {
  uint32_t size, pad;
  uint64_t frames, missed_frames; /* missed_frames: FRAMES presented at least one refresh late (the
                                   interval since the previous present above 1.5 refresh periods), not
                                   refreshes missed: a frame several refreshes late counts once. Live
                                   sessions only, from the 91st frame on (headless: always 0) */
  float gpu_ms_last, gpu_ms_mean, gpu_ms_max;
  float render_scale, render_scale_lowest;
  float cpu_apply_ms, cpu_update_ms, cpu_record_ms;
  float pass_ms[8];             /* GPU ms per stage (ABI 1.4; 0 before): 0 left eye (BOTH eyes when
                                   pass_flags bit 1), 1 right eye, 2 lens correction, 3 the work
                                   before the eyes (shadow maps, particle/wave steps, canvases),
                                   4 panels and 2D drawings, 5 water capture, 6 HDR tone and bloom,
                                   7 the library's interface (controllers, plate, menu, fade,
                                   loading display) */
  uint32_t commands_applied, batches_waiting;
  uint64_t queue_bytes_used, upload_bytes_last_second;
  uint32_t models_instances, models_drawn, models_culled, models_too_far;
  uint32_t models_lod_near, models_lod_far, models_animated, models_draw_calls_per_eye;
  uint64_t models_triangles_per_eye;
  float models_cpu_prepare_ms, models_cpu_record_ms;
  uint32_t panels_count, pad2;
  uint64_t panels_texture_bytes;
  uint32_t drawings_rendered;
  float drawings_gpu_ms;
  uint32_t water_captures, water_surfaces;
  uint64_t water_vertices;
  uint32_t water_capture_width, water_capture_height; /* the last capture's pixels (0: none) */
  uint32_t water_local_lights;  /* local lights in the last surface's highlights */
  uint32_t pad3;
  /* 2D drawings (ABI 1.3): drawings_rendered above = redraws in the last frame (0 while nothing
     changed), drawings_gpu_ms = GPU time of the newest frame with redraws whose timing came back */
  uint32_t drawings_count;      /* drawings alive */
  uint32_t drawings_attached;   /* panels showing drawings */
  float drawings_cpu_ms;        /* CPU time recording the last frame's redraws */
  uint32_t pad4;
  uint64_t drawings_redraws_total;  /* redraws so far */
  uint64_t drawings_texture_bytes;  /* bytes of the panels' drawing textures */
  uint64_t missed_frames_loading;   /* ABI 1.4: of missed_frames, those while the loading display was up */
  uint32_t loading_phase;           /* ABI 1.4: 0 idle, 1 fading in, 2 loading, 3 warming, 4 fading out */
  uint32_t pass_flags;              /* ABI 1.4: bit 0 pass_ms measured; bit 1 the eyes were ONE pass
                                       (multiview: pass_ms[0] is both eyes, pass_ms[1] is 0) */
  uint64_t pass_frame;              /* ABI 1.4: the frame pass_ms were measured in (a few frames back) */
} CbhmdStatistics;

/* [#26] Native thumbstick locomotion (input; 36 bytes). Off until enabled. */
typedef struct {
  uint32_t size;
  uint8_t enabled, vignette, move_hand, turn_hand; /* hands 0 left, 1 right */
  float speed;                  /* m/s at full stick */
  float snap_angle;             /* radians */
  float snap_dead_time, snap_repeat; /* seconds */
  float deadzone, snap_threshold, snap_rearm; /* stick deflections 0..1 */
} CbhmdLocomotion;

/* [#27] Where the head may walk (input; 40 bytes). */
typedef struct {
  uint32_t size;
  uint32_t bounds_kind;         /* 0 none, 1 square about the origin (clamped), 2 circle (pulled back) */
  float bounds_size;            /* half side or radius, metres */
  float body_radius;            /* metres around the head */
  uint32_t collider_count;      /* colliders: CbhmdVec3 (x, z, radius) each */
  uint32_t grid_columns, grid_rows; /* blocked-cell grid; 0 = none */
  float grid_origin_x, grid_origin_z; /* the first cell's low corner */
  float grid_cell;              /* a cell's side, metres */
} CbhmdWalkArea;

/* [#29] (input; 8 bytes). */
typedef struct {
  uint32_t size;
  uint8_t show_controllers, show_ghosts, show_prompts, show_pointer_rays;
} CbhmdActivation;

/* [#30] (12 bytes; an array element). id: -1 RESUME, -2 REALIGN, -3 RECENTRE (labels ignored),
   0 or more the application's own (label from the pool). */
typedef struct {
  int32_t id;
  uint32_t label_offset, label_len;
} CbhmdMenuEntry;

/* [#96, #97] (input; 56 bytes). The panel faces +Z of its pose; extent in metres. For anchor
   4 (follow gaze) the pose is relative to a frame at the head that turns towards the gaze
   only when it is more than follow_slack radians away, at most follow_turn_rate rad/s. */
typedef struct {
  uint32_t size;
  uint32_t anchor;
  CbhmdPose pose;
  CbhmdVec2 extent;
  uint32_t layer;               /* 0 scene (nearer things hide it), 1 overlay (drawn over the scene) */
  float follow_slack, follow_turn_rate;
} CbhmdPanelPlacement;

/* [#122] One scripted controller (168 bytes). */
typedef struct {
  uint32_t status;              /* hand status */
  uint32_t flags;               /* 1 pose valid, 2 position tracked, 4 tap ready, 8 has ghost,
                                   16 silent, 32 has battery, 64 trackpad touched */
  CbhmdPose pose_room;
  float trigger, grip;
  CbhmdVec2 thumbstick, trackpad;
  uint32_t buttons;             /* as CbhmdHand.buttons; Menu goes through the tap/hold detector */
  CbhmdPose ghost_pose;         /* room; drawn only, while parked */
  float ghost_fade;
  uint32_t battery_percent;
  uint32_t refuse_tap_len;      /* > 0: a tap of this parked controller is refused with this hint */
  uint8_t refuse_tap[64];
} CbhmdScriptedHand;

/* [#122] One scripted frame (input; 392 bytes). */
typedef struct {
  uint32_t size;
  uint32_t flags;               /* 1 head position tracked, 2 recentre, 4 has teleport, 8 wear
                                   sensor reading present, 16 worn */
  CbhmdPose head_room;
  int32_t volume;               /* +1 a volume-up press, -1 down, 0 none */
  float teleport_x, teleport_z, teleport_heading;
  uint32_t pad;
  CbhmdScriptedHand hands[2];
} CbhmdScriptedFrame;

/* ---- Library ---- */
uint32_t cbhmd_abi_version(void);                                                  /* [#1] */
int32_t cbhmd_build_info(uint8_t *buf, uint32_t cap, uint32_t *len);               /* [#2] */
int32_t cbhmd_last_error(uint8_t *buf, uint32_t cap, uint32_t *len);               /* [#3] */
int32_t cbhmd_profile_validate(const uint8_t *json, uint32_t len,
                               uint8_t *summary, uint32_t cap, uint32_t *summary_len); /* [#4] */
int32_t cbhmd_log_level_set(uint32_t level);  /* [#5] 0 error .. 4 trace; default 2 */

/* ---- Sessions ---- */
int32_t cbhmd_session_open(const CbhmdSessionOptions *o, const uint8_t *profile_json, uint32_t len,
                           CbhmdSession **out);                                    /* [#6] */
int32_t cbhmd_session_open_headless(const CbhmdHeadlessOptions *o, const uint8_t *profile_json,
                                    uint32_t len, CbhmdSession **out); /* [#7] len 0: synthetic headset */
int32_t cbhmd_session_end(CbhmdSession *s); /* [#8a] ends it, keeps it: events stay readable (ABI 1.7) */
int32_t cbhmd_session_close(CbhmdSession *s);                                      /* [#8] */
int32_t cbhmd_session_state(CbhmdSession *s, uint32_t *state, uint8_t *reason, uint32_t cap,
                            uint32_t *len);                                        /* [#9] */
int32_t cbhmd_session_info(CbhmdSession *s, CbhmdSessionInfo *out);                /* [#10] */
int32_t cbhmd_settings_get(CbhmdSession *s, CbhmdRuntimeSettings *out);            /* [#11] */
int32_t cbhmd_settings_set(CbhmdSession *s, const CbhmdRuntimeSettings *in);       /* [#12] */
int32_t cbhmd_destroy(CbhmdSession *s, CbhmdHandle h);                             /* [#13] (fonts and drawing fonts: s NULL) */
int32_t cbhmd_resource_status(CbhmdSession *s, CbhmdHandle h, uint32_t *status);   /* [#14]
                                   0 pending (no content yet), 1 loading, 2 ready, 3 failed */

/* ---- Frames, events, statistics ---- */
int32_t cbhmd_frame_wait(CbhmdSession *s, uint64_t after_frame, uint32_t timeout_ms,
                         CbhmdFrame *out);                                         /* [#15] */
int32_t cbhmd_frame_latest(CbhmdSession *s, CbhmdFrame *out);                      /* [#16] */
int32_t cbhmd_events_poll(CbhmdSession *s, CbhmdEvent *buf, uint32_t cap, uint32_t *count); /* [#17] */
int32_t cbhmd_statistics_get(CbhmdSession *s, CbhmdStatistics *out);               /* [#18] */
int32_t cbhmd_capture_eyes(CbhmdSession *s, uint32_t which, uint8_t *out, uint64_t cap,
                           uint32_t *width, uint32_t *height); /* [#19] headless with a GPU */

/* ---- Batches ---- */
int32_t cbhmd_batch_begin(CbhmdSession *s);                                        /* [#20] */
int32_t cbhmd_batch_commit(CbhmdSession *s);                                       /* [#21] */

/* ---- Play space and locomotion (commands) ---- */
int32_t cbhmd_playspace_set(CbhmdSession *s, float yaw, CbhmdVec3 offset);         /* [#22] */
int32_t cbhmd_playspace_place_head(CbhmdSession *s, float world_x, float world_z, float heading); /* [#23] */
int32_t cbhmd_recentre(CbhmdSession *s);                                           /* [#24] */
int32_t cbhmd_eye_height_set(CbhmdSession *s, float calibrated_eye_height);        /* [#25] used
                                   from the next recentre on (the play space's height moves then) */
int32_t cbhmd_playspace_altitude_set(CbhmdSession *s, float altitude);             /* [#25a] ABI 1.8:
                                   the play space's ALTITUDE - its floor's height above the world floor,
                                   metres, -10000..10000 (0: on the ground) - and NOTHING else: native
                                   walking in the same frame (x and z) is never undone; a recentre, placing
                                   the head and cbhmd_playspace_set keep it; everything drawn relative to the
                                   wearer (controllers, ghosts, the plate, the menu, the loading line, head
                                   and gaze panels) moves with it. Applied at once (smooth it in the caller);
                                   CbhmdFrame.altitude reports it. */
int32_t cbhmd_locomotion_set(CbhmdSession *s, const CbhmdLocomotion *l);           /* [#26] */
int32_t cbhmd_walk_area_set(CbhmdSession *s, const CbhmdWalkArea *a, const CbhmdVec3 *colliders,
                            const uint8_t *grid_bits); /* [#27] bits row-major, ceil(columns/8) bytes a row */

/* ---- Controllers, activation, menu (commands) ---- */
int32_t cbhmd_controllers_realign(CbhmdSession *s);                                /* [#28] */
int32_t cbhmd_activation_set(CbhmdSession *s, const CbhmdActivation *a);           /* [#29] */
int32_t cbhmd_menu_set(CbhmdSession *s, const CbhmdMenuEntry *entries, uint32_t count,
                       const uint8_t *label_pool, uint32_t pool_len, const uint8_t *title,
                       uint32_t title_len, const uint8_t *hint, uint32_t hint_len); /* [#30] */
int32_t cbhmd_menu_enabled_set(CbhmdSession *s, uint8_t enabled);                  /* [#31] */
int32_t cbhmd_menu_close(CbhmdSession *s);                                         /* [#32] */

/* ---- Panels ---- */
int32_t cbhmd_panel_create(CbhmdSession *s, const CbhmdPanelPlacement *p, CbhmdHandle *out); /* [#96] */
int32_t cbhmd_panel_place(CbhmdSession *s, CbhmdHandle panel, const CbhmdPanelPlacement *p); /* [#97] */
int32_t cbhmd_panel_visible_set(CbhmdSession *s, CbhmdHandle panel, uint8_t visible);        /* [#98] */
int32_t cbhmd_panel_pixels_set(CbhmdSession *s, CbhmdHandle panel, uint32_t width, uint32_t height,
                               const CbhmdPixelRect *dirty, const uint8_t *rgba, uint64_t len,
                               uint32_t stride); /* [#99] stride 0 = packed; with dirty, rgba is that rectangle */
int32_t cbhmd_panel_pixels_stereo_set(CbhmdSession *s, CbhmdHandle panel, uint32_t width, uint32_t height,
                               const CbhmdPixelRect *left_dirty, const uint8_t *left, uint64_t left_len,
                               const CbhmdPixelRect *right_dirty, const uint8_t *right, uint64_t right_len,
                               uint32_t stride);
    /* [#99a] ABI 1.5: a STEREO panel - a picture for the left eye and one for the right on the same rectangle
       (both width x height, as #99); each eye whole, a dirty rectangle, or not given (NULL, 0: it stays); a
       panel that did not show stereo pictures of this size starts both transparent; #99 makes it mono again */

/* ======================================================================================
 * ABI 1.1: THE SCENE. Matrices are 16 floats in System.Numerics order (M11, M12, ..., M44),
 * which is the column-major order of the same transform. Light colours are linear. TEXT
 * INDICES are UTF-8 byte offsets into the text given.
 * ====================================================================================== */

typedef struct { float m[16]; } CbhmdMat4;
typedef struct { float m[6]; } CbhmdMat3x2;                       /* M11, M12, M21, M22, M31, M32 */
typedef struct { CbhmdVec3 translation; CbhmdVec4 rotation; CbhmdVec3 scale; } CbhmdNodeTransform; /* 40 */
typedef struct {
    uint32_t address_u, address_v;      /* WebGPU values: 1 clamp, 2 repeat, 3 mirror */
    uint32_t mag_filter, min_filter;    /* 1 nearest, 2 linear */
    uint32_t mipmap_filter;             /* 1 nearest, 2 linear */
    float max_anisotropy;
} CbhmdSampler;                                                       /* 24 */
typedef struct {
    uint32_t size, width, height, stride; /* stride 0 = packed */
    uint32_t format;                    /* 0 RGBA8 (the only one in this build) */
    uint32_t color_space;               /* 0 sRGB colour, 1 linear data */
    uint8_t mipmaps, premultiply, pad[2];
} CbhmdImageDesc;                                                     /* 28 */

/* ---- Fonts and text (session-free) ---- */
typedef struct { uint32_t tag; float value; } CbhmdFontVariation;
typedef struct { uint32_t size; float units_per_em; uint32_t glyph_count, axis_count, named_instance_count; } CbhmdFontInfo;
typedef struct { uint32_t size; float em_size, ascent, descent, line_gap, line_height, cap_height, x_height; } CbhmdFontMetrics;
typedef struct { uint32_t text_index, codepoint; int32_t glyph; float advance; } CbhmdGlyphInfo;     /* glyph -1: missing */
typedef struct { uint32_t size; float letter_spacing; uint8_t kerning, pad[3]; } CbhmdShaping;
typedef struct { uint32_t glyph; float x, y, advance; uint32_t text_index; uint8_t missing, pad[3]; } CbhmdShapedGlyph;
typedef struct {
    uint32_t size; float em_size, width, height, ascent, descent, line_gap, line_height;
    uint32_t line_count, glyph_count; uint8_t right_to_left, pad[3];
} CbhmdTextMetrics;
typedef struct {
    uint32_t size; float width;         /* INFINITY: no wrapping */
    uint32_t align;                     /* 0 left, 1 right, 2 centre */
    int32_t max_lines;                  /* -1 none */
    float max_height;                   /* NaN none */
    float letter_spacing; uint8_t break_anywhere, kerning, pad[2];
} CbhmdParagraphOptions;
typedef struct { uint32_t glyph; float x, y, advance; uint32_t text_index, line; uint8_t missing, pad[3]; } CbhmdParagraphGlyph;
typedef struct {
    uint32_t text_start, text_end, next_start; float width, x, baseline;
    uint32_t first_glyph, glyph_count;
    uint32_t end_kind;                  /* 0 text end, 1 line break, 2 wrapped, 3 word broken */
    uint8_t right_to_left, pad[3];
} CbhmdParagraphLine;
typedef struct {
    uint32_t size; float em_size, box_width; uint32_t glyph_count, line_count;
    float content_width, height, ascent, descent, line_height; uint8_t truncated, pad[3]; uint32_t text_end;
} CbhmdParagraphInfo;
typedef struct { uint32_t kind; CbhmdVec2 point, control1, control2; } CbhmdOutlineCommand; /* kind 0 move, 1 line, 2 quad, 3 cubic, 4 close */
typedef struct { uint32_t size; CbhmdVec4 color; uint32_t padding; uint8_t premultiplied, mipmaps, srgb, pad; } CbhmdTextTextureOptions;
typedef struct { uint32_t size, width, height; CbhmdVec2 origin; } CbhmdTextTextureInfo;
typedef struct {
    uint32_t size, pad0; CbhmdHandle font; /* 0 or 1: the dot font */
    float letter_height_px;             /* capital-letter height */
    CbhmdVec4 color, plate_color;       /* sRGB, straight alpha, 0..1 */
    float corner_radius_px, padding_px; uint32_t align; float line_spacing, flash_rate_hz;
    uint32_t fixed_width_px, fixed_height_px; /* 0 = fit the text */
} CbhmdTextPanel;

int32_t cbhmd_font_create(const uint8_t *bytes, uint32_t len, uint32_t collection_index, const uint8_t *family_override,
                          uint32_t family_len, const CbhmdFontVariation *variations, uint32_t variation_count,
                          CbhmdHandle *out); /* [#33] variations (ABI 1.4): the font at that location of its design
                          space (tag: four characters, the first in the lowest byte); none: its default instance */
int32_t cbhmd_font_info(CbhmdHandle font, CbhmdFontInfo *out, uint8_t *family, uint32_t cap, uint32_t *len); /* [#34] */
int32_t cbhmd_font_metrics(CbhmdHandle font, float size, CbhmdFontMetrics *out);                            /* [#35] */
int32_t cbhmd_font_glyphs(CbhmdHandle font, const uint8_t *text, uint32_t len, float size, CbhmdGlyphInfo *out,
                          uint32_t cap, uint32_t *count); /* [#36] */
int32_t cbhmd_text_shape(CbhmdHandle font, const uint8_t *text, uint32_t len, float size, const CbhmdShaping *opt,
                         CbhmdShapedGlyph *out, uint32_t cap, uint32_t *count, CbhmdTextMetrics *metrics,
                         float *line_widths, uint32_t line_cap); /* [#37] + the line widths */
int32_t cbhmd_text_paragraph(CbhmdHandle font, const uint8_t *text, uint32_t len, float size, const CbhmdParagraphOptions *opt,
                             CbhmdParagraphGlyph *glyphs, uint32_t glyph_cap, CbhmdParagraphLine *lines, uint32_t line_cap,
                             CbhmdParagraphInfo *info); /* [#38] */
int32_t cbhmd_font_glyph_outline(CbhmdHandle font, int32_t glyph, CbhmdOutlineCommand *out, uint32_t cap, uint32_t *count); /* [#39] */

/* ---- Textures ---- */
int32_t cbhmd_texture_create(CbhmdSession *s, const CbhmdImageDesc *d, const void *pixels, uint64_t len, const uint8_t *label,
                             uint32_t label_len, CbhmdHandle *out); /* [#40] */
int32_t cbhmd_texture_update(CbhmdSession *s, CbhmdHandle tex, const CbhmdPixelRect *rect, const void *pixels, uint64_t len,
                             uint32_t stride); /* [#41] rect required (the whole texture: 0, 0, width, height); pixels are
                             that region's rows */
int32_t cbhmd_text_texture_create(CbhmdSession *s, CbhmdHandle font, const uint8_t *text, uint32_t len, float size,
                                  const CbhmdParagraphOptions *p, const CbhmdTextTextureOptions *o, CbhmdHandle *out,
                                  CbhmdTextTextureInfo *info); /* [#43] */

/* ---- Models ---- */
typedef struct { uint32_t size, upload_pause_ms; uint64_t upload_bytes_per_step; /* 0 = at once */ uint32_t max_anisotropy, pad; } CbhmdModelOptions;
int32_t cbhmd_model_create(CbhmdSession *s, const uint8_t *cbmd, uint64_t len, const CbhmdModelOptions *o, CbhmdHandle *out); /* [#44] one model */
int32_t cbhmd_model_set_create(CbhmdSession *s, const uint8_t *cbmd, uint64_t len, const CbhmdModelOptions *o, CbhmdHandle *out,
                               uint32_t cap, uint32_t *count); /* [#44a] several models sharing textures */
int32_t cbhmd_model_material_texture_transform_set(CbhmdSession *s, CbhmdHandle model, int32_t material, uint32_t kind,
                                                   CbhmdMat3x2 transform); /* [#46] kind 0 base, 1 metal-rough, 2 normal, 3 occlusion, 4 emissive */

/* ---- Instances ---- */
#define CBHMD_INSTANCE_VISIBLE 1u
#define CBHMD_INSTANCE_NEVER_CULL 2u
#define CBHMD_INSTANCE_CASTS_SHADOWS 4u
#define CBHMD_INSTANCE_RECEIVES_SHADOWS 8u
#define CBHMD_INSTANCE_PUBLISH_POSE 16u
#define CBHMD_INSTANCE_OWNED_BY_LOD 32u
typedef struct { CbhmdVec3 tint; float alpha, emissive_strength; CbhmdVec3 highlight; } CbhmdInstanceLook; /* 32 */
int32_t cbhmd_instance_create_model(CbhmdSession *s, CbhmdHandle model, CbhmdMat4 world, uint32_t flags, CbhmdHandle *out); /* [#47] */
int32_t cbhmd_instance_create_mesh(CbhmdSession *s, CbhmdHandle mesh, CbhmdHandle material, CbhmdMat4 world, uint32_t flags,
                                   CbhmdHandle *out); /* [#48] */
int32_t cbhmd_instance_material_set(CbhmdSession *s, CbhmdHandle inst, CbhmdHandle material); /* [#48a] mesh instances */
int32_t cbhmd_instance_world_set(CbhmdSession *s, CbhmdHandle inst, CbhmdMat4 world);         /* [#49] */
int32_t cbhmd_instance_look_set(CbhmdSession *s, CbhmdHandle inst, const CbhmdInstanceLook *l); /* [#50] */
int32_t cbhmd_instance_flags_set(CbhmdSession *s, CbhmdHandle inst, uint32_t flags, uint32_t mask); /* [#51] */
int32_t cbhmd_instance_anchor_set(CbhmdSession *s, CbhmdHandle inst, uint32_t anchor); /* [#52] 0 world, 1 head, 2 left, 3 right hand */
int32_t cbhmd_instance_node_visibility_set(CbhmdSession *s, CbhmdHandle inst, int32_t node, uint8_t visible); /* [#53] -1 all */
int32_t cbhmd_instance_pose_override_set(CbhmdSession *s, CbhmdHandle inst, const int32_t *nodes, const CbhmdNodeTransform *locals,
                                         uint32_t count, uint32_t mode); /* [#55] 0 set, 1 clear listed, 2 clear all */
int32_t cbhmd_instance_pose_read(CbhmdSession *s, CbhmdHandle inst, CbhmdMat4 *node_worlds, CbhmdNodeTransform *node_locals,
                                 uint32_t cap, uint32_t *node_count, uint64_t *pose_version, uint64_t *frame); /* [#56] */
int32_t cbhmd_instance_bounds_read(CbhmdSession *s, CbhmdHandle inst, CbhmdVec3 *min, CbhmdVec3 *max); /* [#57] */

/* ---- Levels of detail ---- */
int32_t cbhmd_lod_create(CbhmdSession *s, CbhmdMat4 world, const CbhmdHandle *instances, const uint32_t *per_level_counts,
                         const float *max_distances, uint32_t level_count, float fade_band, float hysteresis_m,
                         uint8_t never_cull, CbhmdHandle *out); /* [#58] */
int32_t cbhmd_lod_update(CbhmdSession *s, CbhmdHandle lod, CbhmdMat4 world, const float *max_distances, uint32_t level_count,
                         float fade_band, float hysteresis_m, uint8_t never_cull); /* [#59] */

/* ---- Animation ---- */
typedef struct {
    uint32_t size;
    uint32_t op;                        /* 0 play, 1 cross-fade, 2 blend, 3 stop all, 4 stop layer, 5 stop state, 6 set state, 7 fade state */
    uint32_t state_id;                  /* allocated by the caller, per instance */
    int32_t clip;
    uint32_t loop_mode;                 /* 0 loop, 1 ping-pong, 2 once */
    float speed, start_time; int32_t layer; float fade_duration, weight;
    uint32_t set_mask;                  /* op 6: 1 speed, 2 paused, 4 time (seconds), 8 normalized time (both in `time`) */
    float time; uint8_t paused, stop_when_zero, pad[2];
} CbhmdAnimCommand;                                                   /* 52 */
typedef struct {
    uint32_t state_id; int32_t clip, layer;
    uint32_t flags;                     /* 1 active, 2 fading, 4 finished, 8 finished last frame, 16 looped last frame, 32 paused */
    float time, normalized_time, weight, speed; uint32_t loop_count;
} CbhmdAnimState;                                                     /* 36 */
int32_t cbhmd_anim_command(CbhmdSession *s, CbhmdHandle inst, const CbhmdAnimCommand *c); /* [#61] */
int32_t cbhmd_anim_player_set(CbhmdSession *s, CbhmdHandle inst, float speed, uint8_t paused, uint32_t max_states); /* [#62] */
int32_t cbhmd_anim_states_read(CbhmdSession *s, CbhmdHandle inst, CbhmdAnimState *out, uint32_t cap, uint32_t *count,
                               uint64_t *frame); /* [#63] */

/* ---- Meshes and materials ---- */
typedef struct {
    uint32_t size, pad0; CbhmdHandle base_color_texture; CbhmdVec4 base_color; CbhmdSampler sampler;
    float shininess, specular_strength, alpha_cutoff;
    uint32_t alpha_mode;                /* 0 auto, 1 opaque, 2 mask, 3 blend */
    CbhmdMat3x2 texture_transform; uint8_t unlit, double_sided, has_sampler, pad1; uint32_t pad2;
} CbhmdLitMaterial;                                                   /* 104 */
int32_t cbhmd_mesh_create(CbhmdSession *s, const void *vertices, uint32_t vertex_count, const uint32_t *indices,
                          uint32_t index_count, CbhmdHandle *out); /* [#64] vertices: 48 bytes (pos, normal, uv, rgba floats) */
int32_t cbhmd_material_create(CbhmdSession *s, const CbhmdLitMaterial *m, CbhmdHandle *out);        /* [#65] */
int32_t cbhmd_material_update(CbhmdSession *s, CbhmdHandle material, const CbhmdLitMaterial *m);    /* [#66] */

/* ---- The scene's look ---- */
typedef struct { CbhmdVec3 direction, color; float intensity; } CbhmdDirectionalLight;
typedef struct {
    uint32_t size; CbhmdVec3 light_direction; CbhmdVec4 light_color; float light_intensity;
    CbhmdVec3 ambient_color, ambient_ground_color; float exposure; uint8_t has_ground_color, pad[3];
    uint32_t additional_count; CbhmdDirectionalLight additional[8]; /* up to 7 drawn (each takes a local-light place) */
    uint32_t ambient_mode;              /* 0 environment (image-based light from `environment`), 1 hemisphere */
    float environment_intensity;
    CbhmdHandle environment;            /* 0: the hemisphere ambient */
    float environment_rotation;         /* radians about +Y */
    uint32_t pad2;
    CbhmdVec3 ambient_up;               /* the hemisphere's up direction (zero: +Y) */
    uint32_t pad3;
} CbhmdLighting;                                                      /* 336 (296 before ABI 1.2: still accepted) */
typedef struct {
    uint32_t size; uint32_t mode;       /* 0 gradient, 1 environment (a skybox of `environment`), 2 none */
    CbhmdVec3 zenith; float blur, intensity, rotation; CbhmdHandle environment;
    CbhmdVec3 horizon; uint8_t has_horizon, sun_disc, pad[2];
} CbhmdSky;                                                           /* 56 */
typedef struct { uint8_t enabled, pad[3]; CbhmdVec3 color; float start, end, max_amount; } CbhmdFog; /* 28 */
typedef struct { CbhmdHandle base_color, normal, arm; CbhmdVec3 tint; float tile_size; } CbhmdGroundMaterial; /* 40 */
typedef struct {
    uint32_t size; float patch_size; CbhmdVec2 center; float side; /* <= 0: endless */ float height;
    CbhmdGroundMaterial primary, secondary; uint8_t has_secondary, pad[7];
} CbhmdGround;                                                        /* 112 */
typedef struct {
    uint32_t size; float draw_distance, animation_distance, lod_distance_scale;
    uint8_t normal_maps, specular, depth_prepass, frustum_culling, two_pass_double_sided, sort_blended_by_current_pose,
        hidden_area_mask, pad;
} CbhmdQuality;                                                       /* 24 */
int32_t cbhmd_lighting_set(CbhmdSession *s, const CbhmdLighting *l);  /* [#67] */
int32_t cbhmd_sky_set(CbhmdSession *s, const CbhmdSky *k);           /* [#72] */
int32_t cbhmd_fog_set(CbhmdSession *s, const CbhmdFog *f);           /* [#73] */
int32_t cbhmd_fade_set(CbhmdSession *s, CbhmdVec4 color_amount);     /* [#74] */
int32_t cbhmd_ground_create(CbhmdSession *s, const CbhmdGround *g, CbhmdHandle *out); /* [#75] */
int32_t cbhmd_ground_use(CbhmdSession *s, CbhmdHandle ground);       /* [#76] 0 = none */
int32_t cbhmd_tone_mapping_set(CbhmdSession *s, uint32_t op, float exposure, uint8_t hdr); /* [#77] 0 ACES fitted, 1 Khronos PBR
    neutral, 2 Reinhard, 3 ACES (Narkowicz; the default filmic curve), 4 clamp; hdr 1: the HDR path (a half-float target and
    a tone pass; +0.8 ms for both eyes on the development GPU) */
int32_t cbhmd_quality_set(CbhmdSession *s, const CbhmdQuality *q);   /* [#79] */
int32_t cbhmd_vignette_set(CbhmdSession *s, float strength);         /* [#80] */

/* ---- Text panels ---- */
int32_t cbhmd_panel_text_set(CbhmdSession *s, CbhmdHandle panel, const CbhmdTextPanel *t, const uint8_t *text, uint32_t len); /* [#100] */

/* ==== ABI 1.2 ==== */

/* ---- Textures, models, instances ---- */
int32_t cbhmd_animated_texture_create(CbhmdSession *s, const CbhmdImageDesc *frame, uint32_t frame_count, const void *pixels,
                                      uint64_t len, const float *durations_s, uint32_t loop_mode, CbhmdHandle *out);
    /* [#42] frames back to back (each stride * height bytes, RGBA8); one duration (seconds) a frame; loop 0 loop, 1 ping-pong,
       2 once. A texture handle: usable wherever a texture is (materials, grounds, panels, sprites). Its picture follows the
       session's clock from the frame the command is applied in. */
int32_t cbhmd_animated_texture_loop_set(CbhmdSession *s, CbhmdHandle texture, uint32_t loop_mode, uint8_t restart); /* [#42a] */
int32_t cbhmd_model_material_texture_set(CbhmdSession *s, CbhmdHandle model, int32_t material, uint32_t kind,
                                         CbhmdHandle texture); /* [#45] 0 = the model's own texture again */
int32_t cbhmd_instance_morph_weights_set(CbhmdSession *s, CbhmdHandle inst, int32_t node, uint32_t first_target,
                                         const float *weights, uint32_t count);
    /* [#54] the weights REPLACE the clips' for that node until cleared: count 0 clears the node, node -1 clears every node */
typedef struct { uint32_t kind; int32_t level, next_level; float progress; } CbhmdLodState; /* 16; kind 0 not drawn, 1 culled,
                                                   2 beyond the cut-off, 3 one level whole, 4 fading (level out, next_level in) */
int32_t cbhmd_lod_state_read(CbhmdSession *s, CbhmdHandle lod, CbhmdLodState *out, uint64_t *frame); /* [#60] */

/* ---- Lights, shadows, environments, post ---- */
typedef struct {
    uint32_t kind;                      /* 0 point, 1 spot */
    CbhmdVec3 position, direction, color; /* colour linear; direction: where a spotlight points */
    float intensity, range;             /* range: metres (infinity: none) */
    float inner_angle, outer_angle;     /* spotlights: radians from the axis */
    uint8_t casts_shadows, pad[3];      /* spotlights (at most four shadowed at once) */
} CbhmdLocalLight;                                                    /* 60 */
int32_t cbhmd_local_lights_set(CbhmdSession *s, const CbhmdLocalLight *lights, uint32_t count); /* [#68] replaces the list;
    up to 16 shaded, chosen by importance from between the eyes */
typedef struct {
    uint32_t size; uint8_t enabled, pad[3];
    uint32_t map_size;                  /* 512 to 4096 texels a side (shared with the spotlights' maps) */
    uint32_t cascades;                  /* 1 to 4, fitted to both eyes */
    CbhmdVec3 region_min, region_max;   /* the box shadowed (outside: no sun shadow); all zero = no bound.
                                           With 1 cascade the one map covers the box; with more they
                                           follow both eyes inside it */
    uint32_t softness;                  /* 1 hard, 4 (2 x 2), 9 (3 x 3) filtered samples */
    float strength;                     /* 0 (no shadow) to 1 (none of the sun's light) */
    float cascade_reach;                /* metres from the eyes (not positive or infinity: as far as
                                           the box's farthest corner, 30 m without a box; at most 1000) */
    float split_weight;                 /* 0 equal steps to 1 equal ratios */
    float cascade_blend;                /* 0 to 0.5 of each cascade's depth blended into the next */
} CbhmdSunShadows;                                                    /* 60 */
typedef struct { uint32_t size; uint32_t map_size, softness; float strength; } CbhmdSpotShadows; /* 16 */
int32_t cbhmd_shadows_set(CbhmdSession *s, const CbhmdSunShadows *sun, const CbhmdSpotShadows *spot); /* [#69] */
typedef struct {
    uint32_t size, cube_size, irradiance_size, irradiance_source_size, prefiltered_size, prefiltered_mip_levels,
        specular_sample_count, max_source_width; /* 0 = the default */
} CbhmdEnvironmentOptions;                                            /* 32 */
typedef struct {
    uint32_t size; CbhmdVec3 sun_direction, sun_color; float sun_intensity, sun_angular_radius, sun_glow;
    CbhmdVec3 zenith, horizon, ground; float turbidity, intensity; CbhmdVec3 up;
} CbhmdProceduralSky;                                                 /* 96 */
typedef struct { uint32_t size, cube_size, irradiance_size, prefiltered_size, prefiltered_mip_levels; uint8_t procedural, pad[3]; }
    CbhmdEnvironmentInfo;                                             /* 24 */
int32_t cbhmd_environment_create(CbhmdSession *s, uint32_t width, uint32_t height, const float *rgba32f,
                                 const CbhmdEnvironmentOptions *o, CbhmdHandle *out); /* [#70] an equirectangular linear panorama,
    baked on the GPU when applied (some milliseconds of GPU work in that frame) */
int32_t cbhmd_environment_create_procedural(CbhmdSession *s, const CbhmdProceduralSky *p, const CbhmdEnvironmentOptions *o,
                                            CbhmdHandle *out); /* [#71] */
int32_t cbhmd_environment_info(CbhmdSession *s, CbhmdHandle environment, CbhmdEnvironmentInfo *out); /* [#71a] the sizes it is baked at */
int32_t cbhmd_bloom_set(CbhmdSession *s, uint8_t enabled, float threshold, float soft_knee, float intensity, int32_t radius);
    /* [#78] puts the scene on the HDR path; about 4 ms for both eyes on the development GPU */
int32_t cbhmd_water_reflection_environment_set(CbhmdSession *s, CbhmdHandle environment); /* [#95] 0 = the sky's colours */

/* ---- Glow layers and particle systems ---- */
typedef struct {
    CbhmdVec3 position; float size; CbhmdVec3 color; float intensity;
    uint8_t has_pulse, facing, pad[2];  /* facing 0 each eye (camera), 1 fixed (right, up) */
    float pulse_rate, pulse_depth, pulse_phase; CbhmdVec3 right, up;
} CbhmdGlow;                                                          /* 72 */
int32_t cbhmd_glow_layer_create(CbhmdSession *s, uint32_t capacity, uint32_t blend, uint8_t has_near_fade, float near_start,
                                float near_end, CbhmdHandle *out); /* [#81] blend 0 additive, 1 transparent */
int32_t cbhmd_glow_layer_options_set(CbhmdSession *s, CbhmdHandle layer, uint32_t blend, uint8_t has_near_fade, float near_start,
                                     float near_end, uint8_t visible); /* [#81a] */
int32_t cbhmd_glow_layer_set(CbhmdSession *s, CbhmdHandle layer, const CbhmdGlow *glows, uint32_t count); /* [#82] replaces the list */
typedef struct { uint32_t size, capacity, seed, blend; float max_step; } CbhmdParticleOptions; /* 20 */
typedef struct {
    uint32_t size; CbhmdVec3 acceleration; float drag, size_birth, size_death; CbhmdVec3 color_birth, color_death;
    float opacity_birth, opacity_death, intensity, fade_out, stretch_factor, stretch_max;
    uint8_t has_stretch, lit, visible, pad; CbhmdHandle texture; /* 0: the round dot */
} CbhmdParticleSettings;                                              /* 88 */
typedef struct {
    uint32_t shape;                     /* 0 point, 1 sphere, 2 box, 3 cone */
    float radius; CbhmdVec3 half_extents; float angle;
    CbhmdVec3 position, direction; float spread, rate, speed_min, speed_max, life_min, life_max;
} CbhmdParticleEmitter;                                               /* 72 */
typedef struct { double simulated_time; uint64_t steps_taken; uint32_t spawned, alive_at_most, last_step_count, pad; }
    CbhmdEffectState;                                                 /* 32 */
int32_t cbhmd_particles_create(CbhmdSession *s, const CbhmdParticleOptions *o, CbhmdHandle *out); /* [#83] */
int32_t cbhmd_particles_configure(CbhmdSession *s, CbhmdHandle ps, const CbhmdParticleSettings *st, const CbhmdParticleEmitter *emitters,
                                  uint32_t count); /* [#84] the settings and the whole emitter list (at least one) */
int32_t cbhmd_particles_burst(CbhmdSession *s, CbhmdHandle ps, int32_t emitter, uint32_t count); /* [#85] emitter -1 = the first */
int32_t cbhmd_particles_reset(CbhmdSession *s, CbhmdHandle ps); /* [#86] */
int32_t cbhmd_effect_state_read(CbhmdSession *s, CbhmdHandle h, CbhmdEffectState *out, uint64_t *frame); /* [#87] particle
    systems and wave fields */

/* ---- Water ---- */
typedef struct {
    uint32_t size, columns, rows; CbhmdVec2 extent; float wave_speed, damping;
    uint32_t edge_kind, edge_width;     /* 0 reflect, 1 absorb (band of edge_width cells), 2 wrap */
    float steps_per_second; uint32_t max_steps_per_frame;
} CbhmdWaveFieldOptions;                                              /* 44 */
typedef struct {
    uint32_t size;
    uint32_t op;                        /* 0 drop, 1 wake set, 2 wake clear, 3 rain set, 4 rain clear, 5 stir press, 6 stir move,
                                           7 stir release */
    uint32_t slot_or_pointer;           /* a wake's slot 0..7, a stirring pointer's id */
    uint8_t has_point, has_area, pad[2]; /* stirs: a point on the field; rain: an area */
    CbhmdVec2 position;                 /* field units */
    float radius, depth;                /* a drop (also a stir's drop) */
    float strength, bob, bob_rate, wake_radius; /* a wake (also a stir's wake) */
    float rain_rate, radius_min, radius_max, depth_min, depth_max; CbhmdVec2 area_min, area_max; uint32_t seed;
} CbhmdWaveDisturb;                                                   /* 88 */
typedef struct { float direction, wavelength, amplitude, steepness, phase, speed; /* NaN: deep water */ } CbhmdGerstner; /* 24 */
typedef struct {
    uint32_t size; CbhmdVec3 center; CbhmdVec2 extent; float rotation; uint32_t grid;
    CbhmdHandle field;                  /* a wave field or a texture (RGBA16F heights), 0 none */
    CbhmdVec2 field_extent; float height_scale;
    uint8_t displace, has_waves, screen_reflections, local_light_highlights;
    float gravity;                      /* 0 = 9.81 */
    float detail_strength, detail_wavelength, detail_speed; uint32_t detail_seed;
    CbhmdVec3 absorption, scattering_color; float turbidity, refraction, reflectivity, roughness, sun_glint;
    uint8_t has_caustics, receives_shadows, pad[2];
    float caustics_strength, caustics_scale, caustics_speed, caustics_focus, caustics_depth_fade;
    float soft_shore, sheen_strength, sheen_scale, sheen_drift, sheen_slope_gain, sheen_height_gain;
    CbhmdHandle mask; float mask_threshold; CbhmdVec2 flow; uint32_t pad2;
} CbhmdWaterSurface;                                                  /* 192 */
int32_t cbhmd_wave_field_create(CbhmdSession *s, const CbhmdWaveFieldOptions *o, CbhmdHandle *out); /* [#88] */
int32_t cbhmd_wave_field_configure(CbhmdSession *s, CbhmdHandle f, uint32_t what, float wave_speed, float damping, uint32_t edge_kind,
                                   uint32_t edge_width, const float *mask_cells, uint32_t mask_columns, uint32_t mask_rows);
    /* [#89] what: 1 speed, 2 damping, 4 edge, 8 mask (cells NULL: no mask; each side of a mask 8..2048 cells,
       the field's grid, else INVALID_ARGUMENT before any cell is read) */
int32_t cbhmd_wave_field_disturb(CbhmdSession *s, CbhmdHandle f, const CbhmdWaveDisturb *d); /* [#90] */
int32_t cbhmd_wave_field_reset(CbhmdSession *s, CbhmdHandle f); /* [#91] */
int32_t cbhmd_water_surface_create(CbhmdSession *s, const CbhmdWaterSurface *w, const CbhmdGerstner *waves, uint32_t wave_count,
                                   CbhmdHandle *out); /* [#92] the most expensive feature: see the documentation */
int32_t cbhmd_water_surface_update(CbhmdSession *s, CbhmdHandle surface, const CbhmdWaterSurface *w, const CbhmdGerstner *waves,
                                   uint32_t wave_count); /* [#93] */
int32_t cbhmd_water_mask_create(CbhmdSession *s, const uint8_t *coverage, uint32_t columns, uint32_t rows, float threshold,
                                CbhmdHandle *out); /* [#94] coverage 0..255 a cell, rows first row first */

/* ---- Panels showing textures and sprite lists ---- */
typedef struct {
    uint32_t kind;                      /* 0 textured, 1 animated, 2 fill rect, 3 rect outline, 4 line, 5 triangle, 6 quad,
                                           7 fill circle, 8 circle outline, 9 text */
    uint32_t pad0; CbhmdHandle texture; float dest[4];  /* x, y, w, h (panel pixels) */
    float source[4];                    /* x, y, w, h (texture pixels; w <= 0: the whole texture) */
    CbhmdVec2 points[4];                /* corners, line ends, triangle, quad (panel pixels, before `transform`) */
    float color[4];                     /* straight RGBA 0..1 (sRGB-encoded as the picture is) */
    float thickness; uint32_t segments; CbhmdMat3x2 transform;
    CbhmdHandle font; float text_size; uint32_t text_offset, text_len, pad1; /* text in the pool */
} CbhmdSprite;                                                        /* 152 */
int32_t cbhmd_panel_sprites_set(CbhmdSession *s, CbhmdHandle panel, uint32_t width, uint32_t height, uint32_t blend,
                                const CbhmdSprite *sprites, uint32_t count, const uint8_t *text_pool, uint32_t pool_len,
                                uint32_t flags);
    /* [#101] content = a sprite list drawn into a width x height canvas (premultiplied, transparent where nothing is drawn);
       blend: BlendPreset's number; flags 1: nearest filtering */
int32_t cbhmd_panel_texture_set(CbhmdSession *s, CbhmdHandle panel, CbhmdHandle texture); /* [#102] content = a texture (also an
    animated or a text texture), straight alpha */

/* ---- Ray queries ---- */
typedef struct { uint32_t kind, pad; CbhmdHandle handle; CbhmdVec2 pixel; CbhmdVec3 point; float distance; } CbhmdRayHit; /* 40;
    kind 0 none, 1 panel (pixel set), 2 instance (a model instance, mesh instance or the first level's instance of a LOD) */
int32_t cbhmd_ray_cast(CbhmdSession *s, CbhmdVec3 origin, CbhmdVec3 direction, uint32_t targets, CbhmdRayHit *out);
    /* [#104] targets: 1 panels, 2 instances; against the scene as the last frame drew it (instances by their bounds); the first call
       switches the publication of the ray table on (from the next frame) */

/* ---- 2D drawings (ABI 1.3) ----
 * A drawing is described by the application (a CBDS blob: hmd-native-tools/specs/cbds-format.md) and drawn natively
 * into the textures of the panels that show it, ONLY in frames where its description, its clock, its look, its wipe
 * or its size changed and the panel is shown. Pictures, SVG and Lottie documents, brushstroke records and brush tips
 * a description names by the managed side's id are uploaded once (#105b); its text uses DRAWING FONTS (#105a), named
 * with each commit. The binary requests and answers of #109-#111 and #121 are specified in
 * hmd-native-tools/specs/drawing-services-format.md. Colours RGBA8 packed R in the low byte, sRGB, straight alpha. */
typedef struct {
    uint8_t include_background, effects, has_line_fill;
    uint8_t refraction_layer;           /* 0 none, else 1 + a layer of the call's refraction description (its refraction) */
    uint32_t blend;                     /* SessionBlendMode: 0 normal, 1 multiply, 2 screen, 3 overlay, 4 darken, 5 lighten, 6 add */
    float opacity;                      /* 0..1 */
    uint32_t paint;                     /* 0 as authored, 1 line drawing (line_*), 2 flat colours */
    float line_width; uint32_t line_cap, line_join; float line_miter_limit; uint32_t line_width_mode;
    uint32_t line_color, line_fill;     /* packed RGBA8 */
    uint32_t authored_offset, authored_len; /* layers drawn as authored: names in the call's pool, separated by NUL */
    float line_dash_offset;             /* a dashed line paint: its offset and its pattern (a range of the call's dashes) */
    uint32_t line_dash_first, line_dash_count;
} CbhmdDrawingLook;                                                   /* 64 */
typedef struct {
    uint32_t size, width;               /* the texture's pixels (1..4096) */
    CbhmdHandle drawing;                /* shown alone, or the wipe's first */
    CbhmdHandle second;                 /* 0: no wipe; else the drawing the wipe reveals */
    uint32_t height;
    uint32_t wipe_edge;                 /* 0 a straight edge travelling at wipe_angle degrees (0 left to right, 90 top to
                                           bottom), 1 a circle growing from wipe_center (output pixels) */
    float wipe_progress;                /* 0 only the first .. 1 only the second */
    float wipe_angle; CbhmdVec2 wipe_center; float wipe_softness; /* output pixels of the soft band */
    uint32_t pad;
    CbhmdDrawingLook look, second_look;
    /* ABI 1.5: STEREO PANELS (a different picture per eye; a caller's 184-byte struct is mono) */
    CbhmdHandle right;                  /* stereo 1: the right eye's drawing (drawing is the left eye's) */
    CbhmdHandle right_second;           /* stereo 1 with a wipe: the right eye's second drawing (second is the left's) */
    uint32_t stereo;                    /* 0 mono, 1 a PAIR of drawings, 2 one drawing SHIFTED per eye: each layer's
                                           parallax becomes depth (the right eye's picture of a layer of parallax p is
                                           p * eye_separation drawing units to the right of the left eye's: positive is
                                           behind the surface, negative in front, parallax 0 on it) */
    uint32_t flags;                     /* 1 (pair) the right eye's drawings take the left eye's clocks every frame;
                                           2 (shift) the default separation (2 % of the calibrated width);
                                           4 (shift, ABI 1.6) no largest-disparity limit (only the eye separation) */
    float eye_separation;               /* shift: drawing units (0 = mono: one picture, one redraw); scaled down so no
                                           layer's disparity passes max_disparity_deg at the viewing distance, nor -
                                           always - the wearer's eye separation behind the surface */
    float viewing_distance;             /* shift: metres the limits are worked out at; 0 = the panel's distance */
    float max_disparity_deg;            /* ABI 1.6, shift: the largest disparity of any layer, degrees (0 = 2) */
    uint32_t pad2;
} CbhmdDrawingAttach;                                                 /* 224 (216 in 1.5, 184 before) */
typedef struct {
    uint32_t size;                      /* set by the caller */
    uint32_t limited;                   /* 1 by the largest-disparity setting, 2 by the eye separation (behind),
                                           4 the panel's size not known when drawn (held to the default) */
    uint64_t frame;                     /* drawn in this frame; 0: no stereo shift on the panel, or not drawn yet */
    float requested, applied;           /* the separation asked for and drawn with, drawing units */
    float behind_deg, front_deg;        /* the largest disparity behind / in front of the surface, degrees */
    float viewing_distance, eye_separation; /* metres used */
    float metres_per_unit;              /* a drawing unit on the panel */
    float max_disparity_deg;            /* the setting in force (0: none) */
} CbhmdStereoState;                                                   /* 48 */
typedef struct {
    uint32_t size;
    uint32_t mask;                      /* 1 fixed at time, 2 a playback over duration at frames_per_second, 4 speed,
                                           8 looping, 16 max_step, 32 seek to time, 64 play (playing) or pause */
    double time, speed, max_step, duration, frames_per_second;
    uint8_t playing, looping, pad[6];
} CbhmdDrawingClock;                                                  /* 56 */
typedef struct {
    uint32_t size;
    uint32_t flags;                     /* 1 a playback drives it, 2 playing, 4 at the end, 8 published */
    double time; uint64_t frame, redraws;
} CbhmdDrawingClockState;                                             /* 32 */
typedef struct {
    uint32_t size, width, height;
    uint32_t what;                      /* 0 straight-alpha sRGB RGBA8 pixels, 1 a mask by meaning (f32 values) */
    uint32_t meaning;                   /* MaskMeaning: 0 coverage, 1 visible alpha, 2 hard-edged */
    uint8_t include_background, safe_area_overlay, debug_overlay, pad;
} CbhmdDrawingRender;                                                 /* 24 */
typedef struct {
    uint32_t size;
    uint32_t kind;                      /* 1 picture (RGBA8 width x height), 2 SVG markup (flags 1: an SVG document set,
                                           cbds-format.md section 7), 3 Lottie JSON, 4 brushstroke
                                           records (width = count; flags 1: own weights follow), 5 brush tips (flags = count) */
    uint64_t id;                        /* the managed side's id (a CBDS RSRC record's handle; ids are per kind); not 0 */
    uint32_t flags, width, height;
    uint32_t svg_features;              /* 1 mix-blend modes, 2 non-scaling strokes */
    uint32_t lottie_max_repeater_copies; uint8_t lottie_draw_solid_layers, pad[3];
} CbhmdDrawingResource;                                               /* 40 */
typedef struct {
    uint32_t size, pad;                 /* size: set by the caller (as many bytes are written) */
    uint64_t drawings_alive;            /* retained 2D drawings in the process (every session's and the services') */
    uint64_t bound_parts_alive;         /* the sessions' drawing-thread parts alive */
    uint64_t bound_parts_leaked;        /* such parts ever let go without being dropped (0 expected) */
    uint64_t drawing_fonts;             /* drawing fonts held (process-wide, #105a) */
    uint64_t resources;                 /* uploaded resources held (process-wide, #105b) */
    uint8_t service_gpu, pad2[7];       /* 1: the services' own GPU device exists (renders without a session) */
} CbhmdDrawingCounts;                                                 /* 56 */
int32_t cbhmd_panel_drawing_attach(CbhmdSession *s, CbhmdHandle panel, const CbhmdDrawingAttach *a, const uint8_t *names,
    uint32_t names_len, const float *dashes, uint32_t dash_count, const uint8_t *refractions, uint64_t refractions_len);
    /* [#103] content = drawings; a NULL: no drawing any more (the panel hides) */
int32_t cbhmd_panel_stereo_state(CbhmdSession *s, CbhmdHandle panel, CbhmdStereoState *out);
    /* [#103b] ABI 1.6: what a panel's stereo shift was last drawn with */
int32_t cbhmd_drawing_create(CbhmdSession *s, CbhmdHandle *out);                    /* [#105] an empty drawing */
int32_t cbhmd_drawing_font_create(const uint8_t *bytes, uint32_t len, const uint8_t *name, uint32_t name_len,
    const CbhmdFontVariation *variations, uint32_t variation_count, CbhmdHandle *out); /* [#105a] process-wide; text asks for
    it by name; cbhmd_destroy(NULL, font) releases it */
int32_t cbhmd_drawing_resource_set(const CbhmdDrawingResource *r, const uint8_t *data, uint64_t len, const CbhmdHandle *fonts,
    uint32_t font_count, const uint8_t *family, uint32_t family_len); /* [#105b] process-wide; read and checked now (an SVG's
    text uses the drawing fonts given and the family) */
int32_t cbhmd_drawing_resource_release(uint32_t kind, uint64_t id);                 /* [#105c] (ids are per kind) */
int32_t cbhmd_drawing_live_set(CbhmdSession *s, uint64_t id, uint32_t width, uint32_t height, const uint8_t *rgba, uint64_t len);
    /* [#105d] a LIVE picture (RSRC kind 6) for this session's drawings: straight RGBA8, rows top first */
int32_t cbhmd_drawing_live_write(CbhmdSession *s, uint64_t id, const CbhmdPixelRect *region, const uint8_t *rgba, uint64_t len);
    /* [#105e] pixels into a region of it (tight rows): its drawings are drawn again, no new description */
int32_t cbhmd_drawing_live_release(CbhmdSession *s, uint64_t id);                  /* [#105f] */
int32_t cbhmd_drawing_scene_set(CbhmdSession *s, CbhmdHandle drawing, const uint8_t *cbds, uint64_t len, const CbhmdHandle *fonts,
    uint32_t font_count);               /* [#106] the whole description, read now; made into the drawing by the frame loop */
int32_t cbhmd_drawing_clock_set(CbhmdSession *s, CbhmdHandle drawing, const CbhmdDrawingClock *c); /* [#107] */
int32_t cbhmd_drawing_clock_read(CbhmdSession *s, CbhmdHandle drawing, CbhmdDrawingClockState *out); /* [#108] as last published */
int32_t cbhmd_drawing_render(CbhmdSession *s, const uint8_t *cbds, uint64_t len, const CbhmdHandle *fonts, uint32_t font_count,
    const CbhmdDrawingRender *r, const uint8_t *layer, uint32_t layer_len, void *out, uint64_t cap); /* [#109] WAITS for the GPU
    (the session's, or the library's own when s is NULL); out: width x height x 4 bytes */
int32_t cbhmd_drawing_text(const uint8_t *request, uint32_t len, uint8_t *out, uint32_t cap, uint32_t *out_len); /* [#110] */
int32_t cbhmd_geometry(const uint8_t *request, uint32_t len, uint8_t *out, uint32_t cap, uint32_t *out_len);     /* [#111] */
int32_t cbhmd_svg_info(const uint8_t *request, uint32_t len, uint8_t *out, uint32_t cap, uint32_t *out_len);   /* [#113a] */
int32_t cbhmd_svg_part_bounds(const uint8_t *cbds, uint64_t len, const CbhmdHandle *fonts, uint32_t font_count, uint32_t element,
    const uint8_t *part, uint32_t part_len, float *out, uint8_t *found); /* [#113b] x, y, width, height (drawing units) of an SVG
    element's part at the description's time; found 0: not an SVG element, or the part draws nothing */
int32_t cbhmd_lottie_warnings(const uint8_t *json, uint32_t len, uint32_t max_repeater_copies, uint8_t draw_solid_layers,
    uint8_t *out, uint32_t cap, uint32_t *out_len);                    /* [#115a] */
int32_t cbhmd_detail_from_edges(const uint8_t *rgba, uint64_t len, uint32_t width, uint32_t height, float smoothing,
    float full_detail_percentile, float *out, uint64_t cap);            /* [#120a] edge strength 0..1, width x height floats;
                                                                           cap (floats) too small: BUFFER_TOO_SMALL naming the count */
int32_t cbhmd_drawing_ownership_map(const uint8_t *cbds, uint64_t len, const CbhmdHandle *fonts, uint32_t font_count,
    const uint8_t *layer, uint32_t layer_len, uint32_t width, uint32_t height, uint8_t *out, uint32_t cap, uint32_t *out_len); /* [#121] */
int32_t cbhmd_drawing_debug_counts(CbhmdDrawingCounts *out); /* [#121a] the process's 2D objects held natively now (leak checks) */

/* ---- Headless ---- */
int32_t cbhmd_headless_step(CbhmdSession *s, const CbhmdScriptedFrame *f, CbhmdFrame *out); /* [#122] one simulated
    frame on the calling thread (every queued command applied); out NULL: the snapshot is not copied */

/* ==== ABI 1.4 ==== */

/* ---- The loading display ----
   While the application loads, the library shows a calm field of one colour over the whole view
   and (flags bit 0) one line, gently world-locked (it follows the gaze lazily). Meanwhile the
   world is not drawn, models load UNPACED, the frame's command budget is 50 ms instead of 1 ms
   (frames may be late under the field; they keep coming, tracking and the display go on), the
   activation flow waits (no parked controllers, plate or arrows; a menu tap aligns nothing) and
   the hold-MENU menu cannot be opened. At the end what stalls on first use is WARMED under the
   field (the world drawn completely: pipelines, buffers, uploads, the 2D drawings' first redraws)
   before it fades out. Both calls are COMMANDS, ordered with the caller's other commands. */
typedef struct CbhmdLoadingOptions {
  uint32_t size;
  uint32_t flags;               /* bit 0 show the line; bit 1 the default line "LOADING..." (text ignored) */
  float color[3];               /* the field, linear RGB */
  uint8_t text_color[4];        /* the line, sRGB, straight alpha */
  float fade_in, fade_out;      /* seconds (0: at once; a session's first frame is covered at once) */
  const uint8_t *text;          /* UTF-8, at most 200 bytes */
  uint32_t text_len;
  uint32_t pad;
} CbhmdLoadingOptions;          /* 48 */
typedef struct {
  uint32_t size;
  uint32_t phase;               /* 0 idle, 1 fading in, 2 loading, 3 warming, 4 fading out */
  float cover;                  /* how much of the view the field covers, 0..1 */
  uint32_t end;                 /* 0 no end asked for, 1 when ready, 2 now */
  double seconds;               /* since the begin (0 while idle) */
  uint32_t models, models_done; /* models known; made or failed */
  uint32_t instances_waiting, lods_waiting; /* waiting for a model still being made */
  uint32_t warm_frames, warm_pipelines; /* of the current or last loading */
  uint64_t missed_while_up;     /* late frames (as CbhmdStatistics.missed_frames: each frame at least one
                                   refresh late counts once) while the display was up, this session */
  uint32_t completed, pad;      /* loadings completed */
  double last_seconds;          /* the last completed loading: begin to fade-out */
} CbhmdLoadingState;            /* 72 */
int32_t cbhmd_loading_begin(CbhmdSession *s, const CbhmdLoadingOptions *o); /* [#123] */
int32_t cbhmd_loading_end(CbhmdSession *s, uint32_t mode); /* [#124] 0 when everything sent before is ready
    (models made or failed, levels of detail made), 1 now; then warming, the fade-out, events 29 and 30 */
int32_t cbhmd_loading_state(CbhmdSession *s, CbhmdLoadingState *out); /* [#125] */

/* ---- The library's own text, fonts ---- */
int32_t cbhmd_interface_font_set(CbhmdSession *s, CbhmdHandle font); /* [#126] a command: the activation
    plate, hints, connection messages, menu, ring and loading line in this font (1: the dot font again) */
typedef struct { uint32_t tag; float min, default_value, max; uint32_t flags; } CbhmdFontAxis; /* 20; tag: four
    characters, the first in the lowest byte; flags bit 0 hidden */
int32_t cbhmd_font_axes(CbhmdHandle font, CbhmdFontAxis *out, uint32_t cap, uint32_t *count); /* [#127] */

/* Layout pins (C11; the gate compiles them). */
#if defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L && !defined(__cplusplus)
#include <stddef.h>
_Static_assert(sizeof(CbhmdPose) == 28, "CbhmdPose");
_Static_assert(sizeof(CbhmdSessionOptions) == 144, "CbhmdSessionOptions");
_Static_assert(offsetof(CbhmdSessionOptions, controller_use) == 136, "CbhmdSessionOptions.controller_use");
_Static_assert(offsetof(CbhmdSessionOptions, interface_font) == 128, "CbhmdSessionOptions.interface_font");
_Static_assert(offsetof(CbhmdSessionOptions, loading_at_start) == 120, "CbhmdSessionOptions.loading_at_start");
_Static_assert(offsetof(CbhmdSessionOptions, queue_bytes) == 72, "CbhmdSessionOptions.queue_bytes");
_Static_assert(offsetof(CbhmdSessionOptions, record_room_every) == 112, "CbhmdSessionOptions.record_room_every");
_Static_assert(sizeof(CbhmdHeadlessOptions) == 40, "CbhmdHeadlessOptions");
_Static_assert(offsetof(CbhmdHeadlessOptions, base) == 32, "CbhmdHeadlessOptions.base");
_Static_assert(sizeof(CbhmdSessionInfo) == 288, "CbhmdSessionInfo");
_Static_assert(offsetof(CbhmdSessionInfo, abi_version) == 284, "CbhmdSessionInfo.abi_version");
_Static_assert(sizeof(CbhmdRuntimeSettings) == 52, "CbhmdRuntimeSettings");
_Static_assert(sizeof(CbhmdHand) == 100, "CbhmdHand");
_Static_assert(sizeof(CbhmdFrame) == 360, "CbhmdFrame");
_Static_assert(offsetof(CbhmdFrame, altitude) == 352, "CbhmdFrame.altitude");
_Static_assert(offsetof(CbhmdFrame, hands) == 88, "CbhmdFrame.hands");
_Static_assert(offsetof(CbhmdFrame, menu_highlighted) == 336, "CbhmdFrame.menu_highlighted");
_Static_assert(sizeof(CbhmdEvent) == 312, "CbhmdEvent");
_Static_assert(offsetof(CbhmdEvent, text) == 52, "CbhmdEvent.text");
_Static_assert(sizeof(CbhmdStatistics) == 272, "CbhmdStatistics");
_Static_assert(offsetof(CbhmdStatistics, missed_frames_loading) == 248, "CbhmdStatistics.missed_frames_loading");
_Static_assert(offsetof(CbhmdStatistics, pass_frame) == 264, "CbhmdStatistics.pass_frame");
_Static_assert(sizeof(CbhmdLoadingOptions) == 48, "CbhmdLoadingOptions");
_Static_assert(offsetof(CbhmdLoadingOptions, text) == 32, "CbhmdLoadingOptions.text");
_Static_assert(sizeof(CbhmdLoadingState) == 72, "CbhmdLoadingState");
_Static_assert(offsetof(CbhmdLoadingState, last_seconds) == 64, "CbhmdLoadingState.last_seconds");
_Static_assert(sizeof(CbhmdFontAxis) == 20, "CbhmdFontAxis");
_Static_assert(offsetof(CbhmdStatistics, drawings_count) == 216, "CbhmdStatistics.drawings_count");
_Static_assert(offsetof(CbhmdStatistics, drawings_redraws_total) == 232, "CbhmdStatistics.drawings_redraws_total");
_Static_assert(sizeof(CbhmdDrawingLook) == 64, "CbhmdDrawingLook");
_Static_assert(offsetof(CbhmdDrawingLook, line_dash_offset) == 52, "CbhmdDrawingLook.line_dash_offset");
_Static_assert(offsetof(CbhmdDrawingLook, authored_offset) == 44, "CbhmdDrawingLook.authored_offset");
_Static_assert(sizeof(CbhmdDrawingAttach) == 224, "CbhmdDrawingAttach");
_Static_assert(offsetof(CbhmdDrawingAttach, max_disparity_deg) == 216, "CbhmdDrawingAttach.max_disparity_deg");
_Static_assert(sizeof(CbhmdStereoState) == 48, "CbhmdStereoState");
_Static_assert(offsetof(CbhmdStereoState, requested) == 16, "CbhmdStereoState.requested");
_Static_assert(offsetof(CbhmdDrawingAttach, right) == 184, "CbhmdDrawingAttach.right");
_Static_assert(offsetof(CbhmdDrawingAttach, stereo) == 200, "CbhmdDrawingAttach.stereo");
_Static_assert(offsetof(CbhmdDrawingAttach, eye_separation) == 208, "CbhmdDrawingAttach.eye_separation");
_Static_assert(offsetof(CbhmdDrawingAttach, wipe_center) == 40, "CbhmdDrawingAttach.wipe_center");
_Static_assert(offsetof(CbhmdDrawingAttach, look) == 56, "CbhmdDrawingAttach.look");
_Static_assert(offsetof(CbhmdDrawingAttach, second_look) == 120, "CbhmdDrawingAttach.second_look");
_Static_assert(sizeof(CbhmdDrawingClock) == 56, "CbhmdDrawingClock");
_Static_assert(offsetof(CbhmdDrawingClock, playing) == 48, "CbhmdDrawingClock.playing");
_Static_assert(sizeof(CbhmdDrawingClockState) == 32, "CbhmdDrawingClockState");
_Static_assert(sizeof(CbhmdDrawingRender) == 24, "CbhmdDrawingRender");
_Static_assert(sizeof(CbhmdDrawingResource) == 40, "CbhmdDrawingResource");
_Static_assert(offsetof(CbhmdDrawingResource, lottie_draw_solid_layers) == 36, "CbhmdDrawingResource.lottie_draw_solid_layers");
_Static_assert(sizeof(CbhmdDrawingCounts) == 56, "CbhmdDrawingCounts");
_Static_assert(offsetof(CbhmdDrawingCounts, service_gpu) == 48, "CbhmdDrawingCounts.service_gpu");
_Static_assert(offsetof(CbhmdStatistics, water_capture_width) == 200, "CbhmdStatistics.water_capture_width");
_Static_assert(offsetof(CbhmdStatistics, panels_texture_bytes) == 168, "CbhmdStatistics.panels_texture_bytes");
_Static_assert(sizeof(CbhmdLocomotion) == 36, "CbhmdLocomotion");
_Static_assert(sizeof(CbhmdWalkArea) == 40, "CbhmdWalkArea");
_Static_assert(sizeof(CbhmdActivation) == 8, "CbhmdActivation");
_Static_assert(sizeof(CbhmdMenuEntry) == 12, "CbhmdMenuEntry");
_Static_assert(sizeof(CbhmdPanelPlacement) == 56, "CbhmdPanelPlacement");
_Static_assert(sizeof(CbhmdScriptedHand) == 168, "CbhmdScriptedHand");
_Static_assert(sizeof(CbhmdScriptedFrame) == 392, "CbhmdScriptedFrame");
_Static_assert(offsetof(CbhmdScriptedFrame, hands) == 56, "CbhmdScriptedFrame.hands");
_Static_assert(sizeof(CbhmdMat4) == 64, "CbhmdMat4");
_Static_assert(sizeof(CbhmdNodeTransform) == 40, "CbhmdNodeTransform");
_Static_assert(sizeof(CbhmdSampler) == 24, "CbhmdSampler");
_Static_assert(sizeof(CbhmdImageDesc) == 28, "CbhmdImageDesc");
_Static_assert(sizeof(CbhmdFontInfo) == 20, "CbhmdFontInfo");
_Static_assert(sizeof(CbhmdFontMetrics) == 32, "CbhmdFontMetrics");
_Static_assert(sizeof(CbhmdGlyphInfo) == 16, "CbhmdGlyphInfo");
_Static_assert(sizeof(CbhmdShaping) == 12, "CbhmdShaping");
_Static_assert(sizeof(CbhmdShapedGlyph) == 24, "CbhmdShapedGlyph");
_Static_assert(sizeof(CbhmdTextMetrics) == 44, "CbhmdTextMetrics");
_Static_assert(sizeof(CbhmdParagraphOptions) == 28, "CbhmdParagraphOptions");
_Static_assert(sizeof(CbhmdParagraphGlyph) == 28, "CbhmdParagraphGlyph");
_Static_assert(sizeof(CbhmdParagraphLine) == 40, "CbhmdParagraphLine");
_Static_assert(sizeof(CbhmdParagraphInfo) == 48, "CbhmdParagraphInfo");
_Static_assert(offsetof(CbhmdParagraphInfo, text_end) == 44, "CbhmdParagraphInfo.text_end");
_Static_assert(sizeof(CbhmdOutlineCommand) == 28, "CbhmdOutlineCommand");
_Static_assert(sizeof(CbhmdTextTextureOptions) == 28, "CbhmdTextTextureOptions");
_Static_assert(sizeof(CbhmdTextTextureInfo) == 20, "CbhmdTextTextureInfo");
_Static_assert(sizeof(CbhmdTextPanel) == 80, "CbhmdTextPanel");
_Static_assert(offsetof(CbhmdTextPanel, plate_color) == 36, "CbhmdTextPanel.plate_color");
_Static_assert(sizeof(CbhmdModelOptions) == 24, "CbhmdModelOptions");
_Static_assert(sizeof(CbhmdInstanceLook) == 32, "CbhmdInstanceLook");
_Static_assert(sizeof(CbhmdAnimCommand) == 52, "CbhmdAnimCommand");
_Static_assert(sizeof(CbhmdAnimState) == 36, "CbhmdAnimState");
_Static_assert(sizeof(CbhmdLitMaterial) == 104, "CbhmdLitMaterial");
_Static_assert(offsetof(CbhmdLitMaterial, texture_transform) == 72, "CbhmdLitMaterial.texture_transform");
_Static_assert(sizeof(CbhmdLighting) == 336, "CbhmdLighting");
_Static_assert(offsetof(CbhmdLighting, ambient_up) == 320, "CbhmdLighting.ambient_up");
_Static_assert(offsetof(CbhmdLighting, environment) == 304, "CbhmdLighting.environment");
_Static_assert(offsetof(CbhmdLighting, additional) == 72, "CbhmdLighting.additional");
_Static_assert(sizeof(CbhmdSky) == 56, "CbhmdSky");
_Static_assert(offsetof(CbhmdSky, environment) == 32, "CbhmdSky.environment");
_Static_assert(sizeof(CbhmdFog) == 28, "CbhmdFog");
_Static_assert(sizeof(CbhmdGroundMaterial) == 40, "CbhmdGroundMaterial");
_Static_assert(sizeof(CbhmdGround) == 112, "CbhmdGround");
_Static_assert(offsetof(CbhmdGround, secondary) == 64, "CbhmdGround.secondary");
_Static_assert(sizeof(CbhmdQuality) == 24, "CbhmdQuality");
_Static_assert(sizeof(CbhmdLodState) == 16, "CbhmdLodState");
_Static_assert(sizeof(CbhmdLocalLight) == 60, "CbhmdLocalLight");
_Static_assert(offsetof(CbhmdLocalLight, casts_shadows) == 56, "CbhmdLocalLight.casts_shadows");
_Static_assert(sizeof(CbhmdSunShadows) == 60, "CbhmdSunShadows");
_Static_assert(offsetof(CbhmdSunShadows, softness) == 40, "CbhmdSunShadows.softness");
_Static_assert(sizeof(CbhmdSpotShadows) == 16, "CbhmdSpotShadows");
_Static_assert(sizeof(CbhmdEnvironmentOptions) == 32, "CbhmdEnvironmentOptions");
_Static_assert(sizeof(CbhmdProceduralSky) == 96, "CbhmdProceduralSky");
_Static_assert(offsetof(CbhmdProceduralSky, up) == 84, "CbhmdProceduralSky.up");
_Static_assert(sizeof(CbhmdEnvironmentInfo) == 24, "CbhmdEnvironmentInfo");
_Static_assert(sizeof(CbhmdGlow) == 72, "CbhmdGlow");
_Static_assert(offsetof(CbhmdGlow, right) == 48, "CbhmdGlow.right");
_Static_assert(sizeof(CbhmdParticleOptions) == 20, "CbhmdParticleOptions");
_Static_assert(sizeof(CbhmdParticleSettings) == 88, "CbhmdParticleSettings");
_Static_assert(offsetof(CbhmdParticleSettings, texture) == 80, "CbhmdParticleSettings.texture");
_Static_assert(sizeof(CbhmdParticleEmitter) == 72, "CbhmdParticleEmitter");
_Static_assert(sizeof(CbhmdEffectState) == 32, "CbhmdEffectState");
_Static_assert(sizeof(CbhmdWaveFieldOptions) == 44, "CbhmdWaveFieldOptions");
_Static_assert(sizeof(CbhmdWaveDisturb) == 88, "CbhmdWaveDisturb");
_Static_assert(offsetof(CbhmdWaveDisturb, area_min) == 68, "CbhmdWaveDisturb.area_min");
_Static_assert(sizeof(CbhmdGerstner) == 24, "CbhmdGerstner");
_Static_assert(sizeof(CbhmdWaterSurface) == 192, "CbhmdWaterSurface");
_Static_assert(offsetof(CbhmdWaterSurface, mask) == 168, "CbhmdWaterSurface.mask");
_Static_assert(offsetof(CbhmdWaterSurface, flow) == 180, "CbhmdWaterSurface.flow");
_Static_assert(sizeof(CbhmdSprite) == 152, "CbhmdSprite");
_Static_assert(offsetof(CbhmdSprite, transform) == 104, "CbhmdSprite.transform");
_Static_assert(offsetof(CbhmdSprite, font) == 128, "CbhmdSprite.font");
_Static_assert(sizeof(CbhmdRayHit) == 40, "CbhmdRayHit");
#endif

#ifdef __cplusplus
}
#endif

#endif /* CODEBRIX_HMD_H */
