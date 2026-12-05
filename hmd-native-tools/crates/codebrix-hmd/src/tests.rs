//! The C interface called as a C caller would: headless sessions without a GPU (no device,
//! no GPU, deterministic), status codes, the last error, batches, events, panels, the menu.

use super::*;
use crate::scene_api::*;
use crate::types_scene::*;

fn last_error() -> String {
    let mut buf = [0u8; 1024];
    let mut len = 0u32;
    // SAFETY: a writable buffer of its length.
    assert_eq!(unsafe { cbhmd_last_error(buf.as_mut_ptr(), buf.len() as u32, &mut len) }, status::OK);
    String::from_utf8(buf[..len as usize].to_vec()).unwrap()
}

fn headless() -> *mut CbhmdSession {
    let options = HeadlessOptions { size: std::mem::size_of::<HeadlessOptions>() as u32, optics: 1, ..HeadlessOptions::zeroed() };
    let mut s = std::ptr::null_mut();
    // SAFETY: valid pointers; profile length 0: the synthetic headset.
    let st = unsafe { cbhmd_session_open_headless(&options, std::ptr::null(), 0, &mut s) };
    assert_eq!(st, status::OK, "{}", last_error());
    s
}

fn scripted() -> ScriptedFrame {
    let mut f = ScriptedFrame::zeroed();
    f.size = std::mem::size_of::<ScriptedFrame>() as u32;
    f.flags = 1;
    f.head_room = Pose { orientation: Vec4 { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, position: Vec3::default() };
    f
}

fn step(s: *mut CbhmdSession, f: &ScriptedFrame) -> Frame {
    let mut out = Frame { size: std::mem::size_of::<Frame>() as u32, ..Frame::default() };
    // SAFETY: valid pointers.
    let st = unsafe { cbhmd_headless_step(s, f, &mut out) };
    assert_eq!(st, status::OK, "{}", last_error());
    out
}

fn events(s: *mut CbhmdSession) -> Vec<Event> {
    let mut buf = vec![Event::zeroed(); 512];
    let mut n = 0u32;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_events_poll(s, buf.as_mut_ptr(), buf.len() as u32, &mut n) }, status::OK);
    buf.truncate(n as usize);
    buf
}

#[test]
fn the_abi_version_is_one_point_eight_and_the_build_names_wgpu_29_0_3() {
    assert_eq!(cbhmd_abi_version(), 0x0001_0008);
    let mut buf = [0u8; 256];
    let mut len = 0u32;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_build_info(buf.as_mut_ptr(), buf.len() as u32, &mut len) }, status::OK);
    let info = std::str::from_utf8(&buf[..len as usize]).unwrap();
    let fields: Vec<&str> = info.split("; ").collect();
    assert_eq!(fields.len(), 5, "{info}");
    assert_eq!(fields[1], "wgpu 29.0.3", "wgpu stays at exactly 29.0.3");
    assert!(fields[3] == "profile release" || fields[3] == "profile debug");
    // Too small: the needed length, and the text kept for a second try.
    let mut small = [0u8; 4];
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_build_info(small.as_mut_ptr(), 4, &mut len) }, status::BUFFER_TOO_SMALL);
    assert_eq!(len as usize, info.len());
    assert!(last_error().contains("are needed"));
}

#[test]
fn profiles_are_validated_without_opening_anything() {
    // The Samsung HMD Odyssey's profile, from the repository's only copy of it (the
    // SamsungOdyssey package's Profiles folder), read at run time.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/CodeBrix.WebGpu.VR.SamsungOdyssey/Profiles/samsung-hmd-odyssey.profile.json");
    let owned = std::fs::read_to_string(path).expect("the Odyssey profile");
    let text = owned.as_str();
    let mut buf = [0u8; 2048];
    let mut len = 0u32;
    // SAFETY: valid pointers.
    let st = unsafe { cbhmd_profile_validate(text.as_ptr(), text.len() as u32, buf.as_mut_ptr(), buf.len() as u32, &mut len) };
    assert_eq!(st, status::OK, "{}", last_error());
    let summary = std::str::from_utf8(&buf[..len as usize]).unwrap();
    assert!(summary.starts_with("Samsung HMD Odyssey (samsung-hmd-odyssey): protocol family wmr"), "{summary}");
    let broken = text.replace("\"schemaVersion\": 1", "\"schemaVersion\": 99");
    // SAFETY: valid pointers.
    let st = unsafe { cbhmd_profile_validate(broken.as_ptr(), broken.len() as u32, buf.as_mut_ptr(), buf.len() as u32, &mut len) };
    assert_eq!(st, status::PROFILE);
    assert!(last_error().contains("schema"), "{}", last_error());
    let not_utf8 = [0xffu8, 0xfe];
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_profile_validate(not_utf8.as_ptr(), 2, buf.as_mut_ptr(), 2048, &mut len) }, status::INVALID_ARGUMENT);
}

/// A headless session, natively: 90 steps advance the snapshots, a scripted volume
/// press arrives as VolumeUp, a batch of two commands applies in one frame.
#[test]
fn a_headless_session_steps_publishes_frames_and_events_and_applies_batches_whole() {
    let s = headless();
    let mut info = SessionInfo { size: std::mem::size_of::<SessionInfo>() as u32, ..unsafe { std::mem::zeroed() } };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_session_info(s, &mut info) }, status::OK);
    assert_eq!(info.headless, 1);
    assert_eq!(info.abi_version, ABI_VERSION);
    let mut frames = Vec::new();
    for k in 0..90 {
        let mut f = scripted();
        f.volume = i32::from(k == 10);
        frames.push(step(s, &f));
    }
    assert_eq!(frames.last().unwrap().frame, 90);
    assert!(frames.windows(2).all(|w| w[1].frame == w[0].frame + 1 && w[1].time > w[0].time));
    assert!((frames[89].time - 89.0 / 90.0).abs() < 1e-9, "simulated time, one period a step");
    assert_eq!(frames[0].flags & 64, 64, "headless flag");
    let evs = events(s);
    let volume: Vec<&Event> = evs.iter().filter(|e| e.kind == 9).collect();
    assert_eq!(volume.len(), 1);
    assert_eq!(volume[0].frame, 11);
    // A batch of two commands (eye height and the play space) applies in one frame.
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(cbhmd_batch_begin(s), status::OK);
        assert_eq!(cbhmd_eye_height_set(s, 1.2), status::OK);
        assert_eq!(cbhmd_playspace_set(s, 0.5, Vec3 { x: 3.0, y: 1.2, z: -4.0 }), status::OK);
        assert_eq!(cbhmd_batch_commit(s), status::OK);
        assert_eq!(cbhmd_batch_commit(s), status::WRONG_STATE, "no batch open");
    }
    let f = step(s, &scripted());
    assert_eq!(f.playspace_yaw, 0.5);
    assert_eq!((f.playspace_offset.x, f.eye_height), (3.0, 1.2));
    assert!((f.head_world.position.x - 3.0).abs() < 1e-6);
    let mut latest = Frame { size: std::mem::size_of::<Frame>() as u32, ..Frame::default() };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_frame_latest(s, &mut latest) }, status::OK);
    assert_eq!((latest.frame, latest.playspace_offset), (f.frame, f.playspace_offset), "(NaN lens separation: not compared whole)");
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_frame_wait(s, f.frame, 10, &mut latest) }, status::TIMEOUT);
    let mut stats = Statistics { size: std::mem::size_of::<Statistics>() as u32, ..Statistics::default() };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_statistics_get(s, &mut stats) }, status::OK);
    assert_eq!(stats.frames, 91);
    assert_eq!(stats.commands_applied, 2);
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

/// #8a: ending a session keeps its event queue readable (the lines a live session's close-down
/// writes - each controller's LED release, the summary - arrive as Log events during the close),
/// refuses commands from then on, is idempotent, and the session is freed by #8 afterwards.
#[test]
fn an_ended_session_keeps_its_events_readable_until_it_is_freed() {
    let s = headless();
    for k in 0..5 {
        let mut f = scripted();
        f.volume = i32::from(k == 2);
        step(s, &f);
    }
    // SAFETY: a live session pointer.
    unsafe {
        assert_eq!(cbhmd_session_end(s), status::OK, "{}", last_error());
        assert_eq!(cbhmd_session_end(s), status::OK, "idempotent");
        let mut state = 0u32;
        let mut len = 0u32;
        assert_eq!(cbhmd_session_state(s, &mut state, std::ptr::null_mut(), 0, &mut len), status::OK);
        assert_eq!(state, 4, "closed");
        assert_ne!(cbhmd_eye_height_set(s, 1.2), status::OK, "an ended session refuses commands");
    }
    let evs = events(s);
    assert_eq!(evs.iter().filter(|e| e.kind == 9).count(), 1, "the volume press queued before the end is still there: {:?}", evs.iter().map(|e| e.kind).collect::<Vec<_>>());
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
    assert_eq!(unsafe { cbhmd_session_end(std::ptr::null_mut()) }, status::INVALID_ARGUMENT);
}

/// A headless step applies EVERY command queued before it, however long that takes: a live
/// frame stops applying after its time budget (the rest waits for the next frame), but a
/// headless session's frames are simulated, and what a step applies must not depend on how
/// busy the machine is (a picture captured after N steps must be the same on every run).
#[test]
fn a_headless_step_applies_every_command_queued_before_it() {
    let s = headless();
    step(s, &scripted());
    const COMMANDS: u64 = 100_000;
    for k in 0..COMMANDS {
        // SAFETY: a live session pointer. Outside a batch each command is a batch of its own.
        assert_eq!(unsafe { cbhmd_eye_height_set(s, 1.0 + (k % 7) as f32 * 0.1) }, status::OK, "{}", last_error());
    }
    step(s, &scripted());
    let mut stats = Statistics { size: std::mem::size_of::<Statistics>() as u32, ..Statistics::default() };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_statistics_get(s, &mut stats) }, status::OK);
    assert_eq!(u64::from(stats.commands_applied), COMMANDS, "all applied in the one step");
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

/// Walks with the left stick held forward for `frames` frames; `altitude(k)` (when given) is set
/// before step k. Returns every frame.
fn walk(altitude: Option<&dyn Fn(usize) -> f32>, frames: usize) -> Vec<Frame> {
    let s = headless();
    let loco = Locomotion { size: std::mem::size_of::<Locomotion>() as u32, enabled: 1, vignette: 1, move_hand: 0, turn_hand: 1, speed: 1.4, snap_angle: 0.5, snap_dead_time: 0.25, snap_repeat: 0.6, deadzone: 0.15, snap_threshold: 0.7, snap_rearm: 0.35 };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_locomotion_set(s, &loco) }, status::OK, "{}", last_error());
    let mut f = scripted();
    f.hands[0].status = 3;
    f.hands[0].flags = 1;
    f.hands[0].pose_room = Pose { orientation: Vec4 { w: 1.0, ..Vec4::default() }, position: Vec3 { x: -0.2, y: -0.4, z: -0.3 } };
    f.hands[0].thumbstick = Vec2 { x: 0.0, y: 1.0 };
    let mut out = Vec::new();
    for k in 0..frames {
        if let Some(a) = altitude {
            // SAFETY: a live session pointer.
            assert_eq!(unsafe { cbhmd_playspace_altitude_set(s, a(k)) }, status::OK, "{}", last_error());
        }
        out.push(step(s, &f));
    }
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
    out
}

/// ABI 1.8, #25a: the altitude moves ONLY the play space's height. Walking while it changes every
/// frame loses no step (the same path as walking on the ground, frame for frame); every frame
/// reports the altitude it was drawn at and the head is lifted by exactly that much.
#[test]
fn walking_while_the_altitude_changes_loses_no_step_and_the_frame_reports_it() {
    let rising = |k: usize| k as f32 * 2.0 / 90.0;
    let ground = walk(None, 180);
    let flying = walk(Some(&rising), 180);
    for (k, (g, a)) in ground.iter().zip(&flying).enumerate() {
        assert_eq!((a.head_world.position.x, a.head_world.position.z), (g.head_world.position.x, g.head_world.position.z), "frame {k}: the same walking step");
        assert_eq!(a.altitude, rising(k), "frame {k}: the altitude set before it");
        assert!((a.head_world.position.y - (g.head_world.position.y + rising(k))).abs() < 1e-4, "frame {k}: lifted by the altitude");
        assert_eq!(a.eye_height, g.eye_height, "the eye height is its own");
        assert_eq!(a.loco_moved.y, 0.0);
    }
    let walked = -flying.last().unwrap().head_world.position.z;
    assert!((walked - 1.4 * 179.0 / 90.0).abs() < 0.02, "walked at full speed: {walked} m");
}

/// ABI 1.8: a recentre (the Windows buttons, RECENTRE, put on, or the application's), placing the
/// head (#23) and setting the play space (#22) all KEEP the altitude; bad altitudes are refused.
#[test]
fn recentring_placing_the_head_and_setting_the_play_space_keep_the_altitude() {
    let s = headless();
    step(s, &scripted());
    // SAFETY: valid pointers throughout.
    unsafe {
        assert_eq!(cbhmd_playspace_altitude_set(s, 25.0), status::OK);
        assert_eq!(cbhmd_playspace_altitude_set(s, f32::NAN), status::INVALID_ARGUMENT);
        assert!(last_error().contains("altitude"), "{}", last_error());
        assert_eq!(cbhmd_playspace_altitude_set(s, 10_001.0), status::INVALID_ARGUMENT);
        assert_eq!(cbhmd_playspace_altitude_set(s, f32::INFINITY), status::INVALID_ARGUMENT);
    }
    let mut f = scripted();
    // Looking a little down and turned, the head 20 cm lower than at the last recentre.
    f.head_room = Pose { orientation: Vec4 { x: -0.1, y: 0.3, z: 0.0, w: 0.949 }, position: Vec3 { x: 0.1, y: -0.2, z: 0.05 } };
    let up = step(s, &f);
    assert_eq!(up.altitude, 25.0);
    assert!((up.head_world.position.y - (25.0 + 1.6 - 0.2)).abs() < 1e-4, "{}", up.head_world.position.y);
    // A recentre in the air: the world kept, the eye height re-calibrated, the altitude kept.
    f.flags |= 2;
    f.head_room.position = Vec3::default();
    let recentred = step(s, &f);
    f.flags &= !2;
    assert!(events(s).iter().any(|e| e.kind == 1), "Recentred");
    assert_eq!(recentred.altitude, 25.0, "a recentre in the air keeps the altitude");
    assert!((recentred.head_world.position.y - 26.6).abs() < 1e-4, "{}", recentred.head_world.position.y);
    assert!((recentred.head_world.position.x - up.head_world.position.x).abs() < 1e-4);
    // Placing the head (a teleport): x/z as asked, the altitude kept.
    // SAFETY: a live session pointer.
    assert_eq!(unsafe { cbhmd_playspace_place_head(s, 8.0, -3.0, 0.5) }, status::OK);
    let placed = step(s, &f);
    assert_eq!(placed.altitude, 25.0);
    assert!((placed.head_world.position.x - 8.0).abs() < 1e-4 && (placed.head_world.position.z + 3.0).abs() < 1e-4);
    assert!((placed.head_world.position.y - 26.6).abs() < 1e-4);
    // Setting the play space keeps it too (its offset is the part below the altitude).
    // SAFETY: a live session pointer.
    assert_eq!(unsafe { cbhmd_playspace_set(s, 0.0, Vec3 { x: 1.0, y: 1.6, z: 2.0 }) }, status::OK);
    let set = step(s, &f);
    assert_eq!(set.altitude, 25.0);
    assert!((set.head_world.position.y - 26.6).abs() < 1e-4);
    // Back to the ground.
    // SAFETY: a live session pointer.
    assert_eq!(unsafe { cbhmd_playspace_altitude_set(s, 0.0) }, status::OK);
    let down = step(s, &f);
    assert_eq!(down.altitude, 0.0);
    assert!((down.head_world.position.y - 1.6).abs() < 1e-4);
    // A caller of ABI 1.7 (a 352-byte frame) gets everything before the altitude.
    let mut old = Frame { size: 352, altitude: -7.0, ..Frame::default() };
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_frame_latest(s, &mut old) }, status::OK);
    assert_eq!((old.frame, old.altitude), (down.frame, -7.0), "the 1.7 struct ends before the altitude");
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

#[test]
fn panels_take_rgba_pixels_and_stale_handles_are_invalid() {
    let s = headless();
    let p = PanelPlacement { size: std::mem::size_of::<PanelPlacement>() as u32, anchor: 1, pose: Pose { orientation: Vec4 { w: 1.0, ..Vec4::default() }, position: Vec3 { x: 0.0, y: 0.0, z: -1.5 } }, extent: Vec2 { x: 0.4, y: 0.2 }, layer: 1, ..PanelPlacement::default() };
    let mut h = 0u64;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_panel_create(s, &p, &mut h) }, status::OK);
    assert_eq!(h >> 56, 1, "a panel handle");
    let mut st = 9u32;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_resource_status(s, h, &mut st) }, status::OK);
    assert_eq!(st, 0, "no content yet");
    let rgba = vec![200u8; 8 * 4 * 4];
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(cbhmd_panel_pixels_set(s, h, 8, 4, std::ptr::null(), rgba.as_ptr(), rgba.len() as u64, 0), status::OK);
        assert_eq!(cbhmd_panel_pixels_set(s, h, 8, 4, std::ptr::null(), rgba.as_ptr(), 10, 0), status::INVALID_ARGUMENT);
        let r = PixelRect { x: 6, y: 0, width: 4, height: 1 };
        assert_eq!(cbhmd_panel_pixels_set(s, h, 8, 4, &r, rgba.as_ptr(), 16, 0), status::INVALID_ARGUMENT, "outside the picture");
    }
    step(s, &scripted());
    assert!(events(s).iter().any(|e| e.kind == 23 && e.handle == h), "ResourceReady");
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_resource_status(s, h, &mut st) }, status::OK);
    assert_eq!(st, 2);
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(cbhmd_destroy(s, h), status::OK);
        assert_eq!(cbhmd_destroy(s, h), status::INVALID_HANDLE);
        assert_eq!(cbhmd_panel_visible_set(s, h, 1), status::INVALID_HANDLE);
        assert_eq!(cbhmd_panel_place(s, 0, &p), status::INVALID_HANDLE);
    }
    assert!(last_error().contains("not a live Panel"), "{}", last_error());
    step(s, &scripted());
    let mut h2 = 0u64;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_panel_create(s, &p, &mut h2) }, status::OK);
    assert_eq!(h2 as u32, h as u32, "the slot is reused ...");
    assert_ne!(h2, h, "... with a new generation");
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

/// The menu through the C interface: application entries with labels from the pool; hold
/// opens, stick moves, trigger chooses the application's entry.
#[test]
fn the_menu_reports_the_application_entry_chosen() {
    let s = headless();
    let entries = [
        types::MenuEntry { id: -1, label_offset: 0, label_len: 0 },
        types::MenuEntry { id: 5, label_offset: 0, label_len: 7 },
        types::MenuEntry { id: -3, label_offset: 0, label_len: 0 },
    ];
    let pool = b"RESTART";
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(cbhmd_menu_set(s, entries.as_ptr(), 3, pool.as_ptr(), 7, b"GAME MENU".as_ptr(), 9, std::ptr::null(), 0), status::OK);
        let bad = [types::MenuEntry { id: -7, label_offset: 0, label_len: 0 }];
        assert_eq!(cbhmd_menu_set(s, bad.as_ptr(), 1, std::ptr::null(), 0, std::ptr::null(), 0, std::ptr::null(), 0), status::INVALID_ARGUMENT);
    }
    let ready = |f: &mut ScriptedFrame| {
        for (i, h) in f.hands.iter_mut().enumerate() {
            h.status = 3;
            h.flags = 1;
            // Pointing at the floor: no ray on an entry.
            h.pose_room = Pose { orientation: Vec4 { x: -0.56, y: 0.0, z: 0.0, w: 0.83 }, position: Vec3 { x: if i == 0 { -0.2 } else { 0.2 }, y: -0.4, z: -0.3 } };
        }
    };
    let mut f = scripted();
    ready(&mut f);
    f.hands[1].buttons = 1;
    for _ in 0..210 {
        step(s, &f);
    }
    f.hands[1].buttons = 0;
    let opened = step(s, &f);
    assert_eq!(opened.flags & 4, 4, "menu open");
    assert_eq!(opened.menu_highlighted, -1, "RESUME highlighted");
    f.hands[0].thumbstick = Vec2 { x: 0.0, y: -1.0 };
    let moved = step(s, &f);
    assert_eq!(moved.menu_highlighted, 5);
    f.hands[0].thumbstick = Vec2::default();
    f.hands[1].trigger = 1.0;
    let chosen = step(s, &f);
    assert_eq!(chosen.flags & 4, 0, "closed with the choice");
    assert_eq!(chosen.menu_highlighted, i32::MIN);
    let evs = events(s);
    let kinds: Vec<(u32, i32)> = evs.iter().filter(|e| (16..=19).contains(&e.kind)).map(|e| (e.kind, e.i0)).collect();
    assert_eq!(kinds, vec![(16, 0), (17, 5), (19, 5), (18, 0)], "opened, moved, chosen, closed");
    // SAFETY: the session is not used afterwards.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

#[test]
fn bad_arguments_give_a_status_and_a_reason() {
    let mut s = std::ptr::null_mut();
    let mut o = HeadlessOptions { size: std::mem::size_of::<HeadlessOptions>() as u32, ..HeadlessOptions::zeroed() };
    o.optics = 7;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_session_open_headless(&o, std::ptr::null(), 0, &mut s) }, status::INVALID_ARGUMENT);
    assert!(last_error().contains("optics 7"));
    o.optics = 1;
    o.size = 0;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_session_open_headless(&o, std::ptr::null(), 0, &mut s) }, status::INVALID_ARGUMENT);
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_session_open_headless(std::ptr::null(), std::ptr::null(), 0, &mut s) }, status::INVALID_ARGUMENT);
    assert_eq!(cbhmd_log_level_set(9), status::INVALID_ARGUMENT);
    let bad = b"{ not json";
    o.size = std::mem::size_of::<HeadlessOptions>() as u32;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_session_open_headless(&o, bad.as_ptr(), bad.len() as u32, &mut s) }, status::PROFILE);
    let s = headless();
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(cbhmd_eye_height_set(s, 9.0), status::INVALID_ARGUMENT);
        assert_eq!(cbhmd_playspace_set(s, f32::NAN, Vec3::default()), status::INVALID_ARGUMENT);
        let mut stt = 0u32;
        let mut len = 0u32;
        assert_eq!(cbhmd_session_state(s, &mut stt, std::ptr::null_mut(), 0, &mut len), status::OK);
        assert_eq!(stt, 1, "running");
        let mut settings = RuntimeSettings { size: std::mem::size_of::<RuntimeSettings>() as u32, ..RuntimeSettings::default() };
        assert_eq!(cbhmd_settings_get(s, &mut settings), status::OK);
        settings.eye_separation_mode = 2;
        settings.eye_separation_mm = 58.0;
        assert_eq!(cbhmd_settings_set(s, &settings), status::OK);
        settings.reproject = 1 - settings.reproject;
        assert_eq!(cbhmd_settings_set(s, &settings), status::UNSUPPORTED);
        let mut w = 0;
        let mut h = 0;
        assert_eq!(cbhmd_capture_eyes(s, 2, std::ptr::null_mut(), 0, &mut w, &mut h), status::WRONG_STATE, "no GPU: nothing rendered");
        assert_eq!(cbhmd_session_close(s), status::OK);
    }
}

/// The Doto font of the repository's test assets (OFL 1.1; a test asset only), when present.
fn doto() -> Option<Vec<u8>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets/fonts/Doto/Doto-VariableFont_ROND,wght.ttf");
    std::fs::read(path).ok()
}

#[test]
fn fonts_measure_and_lay_out_text_with_utf8_indices_and_go_into_text_panels() {
    let Some(bytes) = doto() else {
        eprintln!("SKIPPED: the Doto test font is not in this tree");
        return;
    };
    let mut font = 0u64;
    // SAFETY: valid pointers and lengths.
    let st = unsafe { cbhmd_font_create(bytes.as_ptr(), bytes.len() as u32, 0, std::ptr::null(), 0, std::ptr::null(), 0, &mut font) };
    assert_eq!(st, status::OK, "{}", last_error());
    assert_eq!(font >> 56, 10, "a font handle");
    let mut m = FontMetrics { size: 32, ..FontMetrics::default() };
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_font_metrics(font, 20.0, &mut m) }, status::OK);
    assert_eq!((m.ascent, m.descent, m.line_height), (19.0, 5.0, 24.0));
    // "é" is two bytes: the glyph after it starts at byte 2.
    let text = "éA";
    let mut glyphs = [GlyphInfo::default(); 4];
    let mut n = 0u32;
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_font_glyphs(font, text.as_ptr(), text.len() as u32, 20.0, glyphs.as_mut_ptr(), 4, &mut n) }, status::OK);
    assert_eq!((n, glyphs[1].text_index, glyphs[1].codepoint), (2, 2, 'A' as u32));
    // A paragraph that wraps: too small buffers first say what they need.
    let p = ParagraphOptions { size: 28, width: 120.0, align: 2, max_lines: -1, max_height: f32::NAN, kerning: 1, ..ParagraphOptions::default() };
    let text = "THE QUICK BROWN FOX";
    let mut info = ParagraphInfo { size: 48, ..ParagraphInfo::default() };
    // SAFETY: as above.
    let st = unsafe { cbhmd_text_paragraph(font, text.as_ptr(), text.len() as u32, 20.0, &p, std::ptr::null_mut(), 0, std::ptr::null_mut(), 0, &mut info) };
    assert_eq!(st, status::BUFFER_TOO_SMALL);
    assert!(info.line_count >= 2 && info.glyph_count >= 16, "{info:?}");
    let mut g = vec![ParagraphGlyph::default(); info.glyph_count as usize];
    let mut l = vec![ParagraphLine::default(); info.line_count as usize];
    // SAFETY: as above.
    let st = unsafe { cbhmd_text_paragraph(font, text.as_ptr(), text.len() as u32, 20.0, &p, g.as_mut_ptr(), g.len() as u32, l.as_mut_ptr(), l.len() as u32, &mut info) };
    assert_eq!(st, status::OK, "{}", last_error());
    assert!(l.iter().all(|line| line.width <= 120.0 + 1e-3), "every line fits the box");
    assert_eq!(l.last().unwrap().end_kind, 0, "the last line ends the text");
    // A text panel in the font, then the font is released (the panel keeps its picture).
    let s = headless();
    let placement = PanelPlacement { size: std::mem::size_of::<PanelPlacement>() as u32, anchor: 1, pose: Pose { orientation: Vec4 { w: 1.0, ..Vec4::default() }, position: Vec3 { z: -1.0, ..Vec3::default() } }, extent: Vec2 { x: 0.5, y: 0.2 }, ..PanelPlacement::default() };
    let mut panel = 0u64;
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_panel_create(s, &placement, &mut panel) }, status::OK);
    let tp = TextPanel { size: 80, font, letter_height_px: 24.0, color: Vec4 { x: 1.0, y: 1.0, z: 0.0, w: 1.0 }, plate_color: Vec4 { w: 0.8, ..Vec4::default() }, padding_px: 8.0, ..TextPanel::default() };
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_panel_text_set(s, panel, &tp, "SCORE 12".as_ptr(), 8) }, status::OK, "{}", last_error());
    step(s, &scripted());
    let mut status_out = 0u32;
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_resource_status(s, panel, &mut status_out) }, status::OK);
    assert_eq!(status_out, 2, "the text panel has its picture");
    // SAFETY: a null session for a font.
    assert_eq!(unsafe { cbhmd_destroy(std::ptr::null_mut(), font) }, status::OK);
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_font_metrics(font, 20.0, &mut m) }, status::INVALID_HANDLE, "a released font is gone");
    // SAFETY: the dot font is never released.
    assert_eq!(unsafe { cbhmd_destroy(std::ptr::null_mut(), 1) }, status::INVALID_HANDLE);
    // SAFETY: live session.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

#[test]
fn scene_commands_are_checked_at_once_and_accepted_without_a_gpu() {
    let s = headless();
    let mut bad = 0u64;
    let blob = [0u8; 16];
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_model_create(s, blob.as_ptr(), 16, std::ptr::null(), &mut bad) }, status::INVALID_ARGUMENT, "not a CBMD blob");
    assert!(last_error().contains("CBMD"), "{}", last_error());
    let world = Mat4 { m: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] };
    // SAFETY: as above; a handle that names no model.
    assert_eq!(unsafe { cbhmd_instance_create_model(s, (6u64 << 56) | (1 << 32) | 99, world, 1, &mut bad) }, status::INVALID_HANDLE);
    let sky = Sky { size: 56, mode: 1, ..Sky::default() };
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_sky_set(s, &sky) }, status::INVALID_HANDLE, "an environment sky names its environment");
    let fog = Fog { enabled: 1, color: Vec3 { x: 0.5, y: 0.6, z: 0.7 }, start: 30.0, end: 10.0, max_amount: 1.0, ..Fog::default() };
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_fog_set(s, &fog) }, status::INVALID_ARGUMENT, "end before start");
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_tone_mapping_set(s, 3, 1.0, 0) }, status::OK);
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_tone_mapping_set(s, 0, 1.0, 1) }, status::OK, "every operator and the HDR path are drawn");
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_tone_mapping_set(s, 5, 1.0, 0) }, status::INVALID_ARGUMENT);
    let q = Quality { size: 24, draw_distance: 120.0, animation_distance: 40.0, lod_distance_scale: 1.0, hidden_area_mask: 1, ..Quality::default() };
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_quality_set(s, &q) }, status::OK);
    let pixels = [255u8; 16];
    let d = ImageDesc { size: 28, width: 2, height: 2, mipmaps: 1, ..ImageDesc::default() };
    let mut tex = 0u64;
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_texture_create(s, &d, pixels.as_ptr(), 16, std::ptr::null(), 0, &mut tex) }, status::OK);
    assert_eq!(tex >> 56, 2);
    // SAFETY: as above: too few pixels.
    assert_eq!(unsafe { cbhmd_texture_create(s, &d, pixels.as_ptr(), 8, std::ptr::null(), 0, &mut tex) }, status::INVALID_ARGUMENT);
    let gr = Ground { size: 112, side: 0.0, primary: GroundMaterial { base_color: tex, tile_size: 2.0, tint: Vec3 { x: 1.0, y: 1.0, z: 1.0 }, ..GroundMaterial::default() }, ..Ground::default() };
    let mut ground = 0u64;
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_ground_create(s, &gr, &mut ground) }, status::OK);
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_ground_use(s, ground) }, status::OK);
    step(s, &scripted());
    // SAFETY: as above.
    assert_eq!(unsafe { cbhmd_destroy(s, ground) }, status::OK);
    // SAFETY: live session.
    assert_eq!(unsafe { cbhmd_session_close(s) }, status::OK);
}

/// ABI 1.5: a stereo panel's two pictures through #99a (both, one eye, a corner of one, neither
/// refused, a dirty rectangle without pixels refused, mono again through #99), and the stereo forms
/// of #103 (a pair of drawings, a drawing shifted per eye; a pair of one drawing, an unknown form, a
/// separation that is not finite refused by name).
#[test]
fn a_panel_takes_a_picture_per_eye_and_drawings_per_eye() {
    use crate::drawing_api::{cbhmd_drawing_create, cbhmd_panel_drawing_attach};
    use crate::types_drawing::DrawingAttach;
    let s = headless();
    let placement = PanelPlacement { size: std::mem::size_of::<PanelPlacement>() as u32, anchor: 1, pose: Pose { orientation: Vec4 { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }, position: Vec3 { x: 0.0, y: 0.0, z: -1.5 } }, extent: Vec2 { x: 0.4, y: 0.2 }, ..PanelPlacement::zeroed() };
    let mut panel = 0u64;
    // SAFETY: valid pointers throughout.
    unsafe {
        assert_eq!(cbhmd_panel_create(s, &placement, &mut panel), status::OK);
        let left = vec![200u8; 4 * 4 * 4];
        let right = vec![90u8; 4 * 4 * 4];
        let null = std::ptr::null();
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, null, left.as_ptr(), left.len() as u64, null, right.as_ptr(), right.len() as u64, 0), status::OK);
        let corner = PixelRect { x: 2, y: 2, width: 2, height: 2 };
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, null, std::ptr::null(), 0, &corner, right.as_ptr(), 16, 0), status::OK);
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, null, std::ptr::null(), 0, null, std::ptr::null(), 0, 0), status::INVALID_ARGUMENT);
        assert!(last_error().contains("neither eye"));
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, &corner, std::ptr::null(), 0, null, right.as_ptr(), 64, 0), status::INVALID_ARGUMENT);
        assert!(last_error().contains("no pixels"), "{}", last_error());
        let outside = PixelRect { x: 3, y: 3, width: 2, height: 2 };
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, null, left.as_ptr(), 64, &outside, right.as_ptr(), 16, 0), status::INVALID_ARGUMENT);
        assert_eq!(cbhmd_panel_pixels_stereo_set(s, panel, 4, 4, null, left.as_ptr(), 8, null, right.as_ptr(), 64, 0), status::INVALID_ARGUMENT, "too few bytes for the left eye");
        step(s, &scripted());
        assert_eq!(cbhmd_panel_pixels_set(s, panel, 4, 4, null, left.as_ptr(), 64, 0), status::OK, "one picture: mono again");
        let (mut a, mut b) = (0u64, 0u64);
        assert_eq!(cbhmd_drawing_create(s, &mut a), status::OK);
        assert_eq!(cbhmd_drawing_create(s, &mut b), status::OK);
        let mut attach = DrawingAttach { size: std::mem::size_of::<DrawingAttach>() as u32, width: 64, height: 32, drawing: a, ..DrawingAttach::default() };
        attach.look.opacity = 1.0;
        attach.second_look.opacity = 1.0;
        let attach_with = |a: &DrawingAttach| cbhmd_panel_drawing_attach(s, panel, a, std::ptr::null(), 0, std::ptr::null(), 0, std::ptr::null(), 0);
        attach.stereo = 1;
        attach.right = b;
        attach.flags = 1;
        assert_eq!(attach_with(&attach), status::OK, "a pair: {}", last_error());
        attach.right = a;
        assert_eq!(attach_with(&attach), status::INVALID_ARGUMENT);
        assert!(last_error().contains("a different drawing for each eye"), "{}", last_error());
        attach.right = 0;
        attach.stereo = 2;
        attach.flags = 2;
        assert_eq!(attach_with(&attach), status::OK, "a shift at the default separation");
        attach.flags = 0;
        attach.eye_separation = f32::NAN;
        assert_eq!(attach_with(&attach), status::INVALID_ARGUMENT);
        assert!(last_error().contains("finite number of drawing units"), "{}", last_error());
        attach.eye_separation = 12.0;
        attach.viewing_distance = -1.0;
        assert_eq!(attach_with(&attach), status::INVALID_ARGUMENT);
        attach.viewing_distance = 0.0;
        attach.stereo = 9;
        assert_eq!(attach_with(&attach), status::INVALID_ARGUMENT);
        // A caller of ABI 1.4 (a 184-byte struct): mono, whatever follows it in memory.
        attach.stereo = 1;
        attach.right = a;
        attach.size = 184;
        assert_eq!(attach_with(&attach), status::OK, "the 1.4 struct is read as mono: {}", last_error());
        step(s, &scripted());
        assert_eq!(cbhmd_session_close(s), status::OK);
    }
}

#[test]
fn a_wave_mask_of_a_size_outside_the_grid_range_is_refused_before_it_is_read() {
    use crate::effects_api::{cbhmd_wave_field_configure, cbhmd_wave_field_create};
    use crate::types_effects::WaveFieldOptions;
    let s = headless();
    let options = WaveFieldOptions { size: std::mem::size_of::<WaveFieldOptions>() as u32, columns: 64, rows: 64, extent: Vec2 { x: 8.0, y: 8.0 }, wave_speed: 1.0, damping: 0.6, edge_kind: 0, edge_width: 0, steps_per_second: 120.0, max_steps_per_frame: 8 };
    let mut field = 0u64;
    // SAFETY: valid pointers.
    assert_eq!(unsafe { cbhmd_wave_field_create(s, &options, &mut field) }, status::OK, "{}", last_error());
    let cells = vec![0.5f32; 64 * 64];
    // The field's own grid: accepted.
    // SAFETY: 64 x 64 floats.
    assert_eq!(unsafe { cbhmd_wave_field_configure(s, field, 8, 1.0, 0.6, 0, 0, cells.as_ptr(), 64, 64) }, status::OK, "{}", last_error());
    // Sizes whose cell count wraps 32 bits, or that are beyond the grid range, or empty: refused
    // as INVALID_ARGUMENT (they panicked into INTERNAL, or copied without limit) - and the
    // 4096-float buffer is never read past its end.
    for (columns, rows) in [(65_536u32, 65_536u32), (100_000, 50_000), (4096, 4096), (0, 64), (64, 0), (4, 64)] {
        // SAFETY: refused before any cell is read.
        let st = unsafe { cbhmd_wave_field_configure(s, field, 8, 1.0, 0.6, 0, 0, cells.as_ptr(), columns, rows) };
        assert_eq!(st, status::INVALID_ARGUMENT, "{columns} x {rows}");
        assert!(last_error().contains("each side 8..=2048"), "{}", last_error());
    }
    // SAFETY: a live session.
    unsafe { cbhmd_session_close(s) };
}
