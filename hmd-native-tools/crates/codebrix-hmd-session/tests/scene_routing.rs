//! The session's scene routing on a headless session WITH a GPU (the machine's Vulkan adapter;
//! every test prints SKIPPED and passes without one): commands that wait for a model, native
//! animation published back as states, clip-finished events, levels of detail taking their
//! levels' first-frame commands, a model's destroy taking its instances, bounds, meshes,
//! textures, grounds and text panels.
//!
//! The model is the graphics crate's hand-built test figure (a skinned stalk with the clip
//! "sway", a node-animated cube with "spin", a 1 s once-clip "nod"), written to a CBMD blob by
//! that crate's test writer: the same blob path a managed model takes.

/// The model types the test writer takes (its `super::model`).
mod model {
    pub use codebrix_hmd_graphics::glam::Vec3;
    pub use codebrix_hmd_graphics::wgpu;
    pub use codebrix_hmd_graphics::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, ModelData, ModelMaterial, ModelTextureSlot};
}
#[path = "../../codebrix-hmd-graphics/tests/support/cbmd_writer.rs"]
mod cbmd_writer;
#[path = "../../codebrix-hmd-graphics/tests/support/figure.rs"]
mod figure;

use std::sync::Arc;

use codebrix_hmd_graphics as g;
use codebrix_hmd_graphics::glam::{Mat4, Vec3, Vec4};
use codebrix_hmd_runtime::offscreen::ScriptedFrame;
use codebrix_hmd_session::scene::{AnimOp, PlaySpec, SceneCommand, instance_flags};
use codebrix_hmd_session::{Command, EventKind, HandleKind, HeadlessOptics, HeadlessOptions, Session};

/// A headless session with a GPU (synthetic optics), or None without a GPU.
fn gpu_session() -> Option<Session> {
    let options = HeadlessOptions { gpu: true, optics: HeadlessOptics::Synthetic, eye_size: Some((320, 320)), ..HeadlessOptions::default() };
    match Session::open_headless(options, None) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            None
        }
    }
}

fn step(s: &Session) {
    s.step(&ScriptedFrame::head(codebrix_hmd_runtime::codebrix_hmd_core::Pose::IDENTITY)).expect("a step");
}

/// Steps until `done` or 600 frames.
fn step_until(s: &Session, done: impl Fn(&Session) -> bool) -> bool {
    for _ in 0..600 {
        step(s);
        if done(s) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    false
}

fn blob() -> Arc<[u8]> {
    let model = figure::figure();
    Arc::from(cbmd_writer::write_models(&[&model]))
}

fn play(state_id: u32, clip: usize, loop_mode: g::AnimationLoopMode) -> PlaySpec {
    PlaySpec { state_id, clip, loop_mode, speed: 1.0, start_time: 0.0, layer: 0 }
}

fn model(s: &Session) -> codebrix_hmd_session::Handle {
    let blob = blob();
    s.create(HandleKind::Model, |h| Command::Scene(Box::new(SceneCommand::ModelCreate { handles: vec![h], blob, pace: None }))).unwrap()
}

fn instance(s: &Session, model: codebrix_hmd_session::Handle, flags: u32) -> codebrix_hmd_session::Handle {
    s.create(HandleKind::ModelInstance, |h| Command::Scene(Box::new(SceneCommand::InstanceCreate { handle: h, model, world: Mat4::from_translation(Vec3::new(0.0, 0.0, -3.0)), flags }))).unwrap()
}

#[test]
fn a_clip_played_before_the_model_is_ready_starts_when_it_is_and_is_published() {
    let Some(s) = gpu_session() else { return };
    let m = model(&s);
    let i = instance(&s, m, instance_flags::VISIBLE);
    // In the same batch as the creation: the model cannot be ready yet; the command waits.
    s.scene_command(SceneCommand::Anim { handle: i, op: AnimOp::Play(play(7, 0, g::AnimationLoopMode::Loop)) }).unwrap();
    step(&s);
    assert!(s.anim_states(i).unwrap().1.is_empty(), "nothing published before the model is ready");
    assert!(step_until(&s, |s| s.resource_status(m).unwrap() == 2), "the model became ready");
    assert!(step_until(&s, |s| !s.anim_states(i).unwrap().1.is_empty()), "states published");
    let (frame0, states) = s.anim_states(i).unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!((states[0].state_id, states[0].clip, states[0].weight), (7, 0, 1.0));
    assert!(states[0].flags & 1 != 0, "active");
    let t0 = states[0].time;
    for _ in 0..9 {
        step(&s);
    }
    let (frame1, states) = s.anim_states(i).unwrap();
    assert_eq!(frame1, frame0 + 9);
    // Nine frames of 1/90 s each later.
    assert!((states[0].time - (t0 + 0.1)).abs() < 1e-4, "time {} after {}", states[0].time, t0);
    let ready: Vec<_> = s.poll_events(256).into_iter().filter(|e| e.kind == EventKind::ResourceReady && e.handle == m.0).collect();
    assert_eq!(ready.len(), 1, "one ResourceReady for the model");
    assert!(s.bounds(i).unwrap().is_some(), "bounds published once the model is ready");
}

#[test]
fn a_once_clip_finishes_with_an_event_and_a_cross_fade_moves_the_weights() {
    let Some(s) = gpu_session() else { return };
    let m = model(&s);
    let i = instance(&s, m, instance_flags::VISIBLE);
    assert!(step_until(&s, |s| s.resource_status(m).unwrap() == 2));
    s.poll_events(1024);
    s.scene_command(SceneCommand::Anim { handle: i, op: AnimOp::Play(play(1, 2, g::AnimationLoopMode::Once)) }).unwrap();
    // "nod" lasts 1 s: 90 frames plus a few.
    let mut finished = Vec::new();
    for _ in 0..100 {
        step(&s);
        finished.extend(s.poll_events(256).into_iter().filter(|e| e.kind == EventKind::ClipFinished));
    }
    assert_eq!(finished.len(), 1, "one ClipFinished");
    assert_eq!((finished[0].handle, finished[0].i0, finished[0].i1), (i.0, 1, 2));
    let (_, states) = s.anim_states(i).unwrap();
    assert!(states[0].flags & 4 != 0, "finished, holding its last frame");
    // Cross-fade to "spin" over 0.5 s: after 0.25 s the weights are half and half.
    s.scene_command(SceneCommand::Anim { handle: i, op: AnimOp::CrossFade(play(2, 1, g::AnimationLoopMode::Loop), 0.5) }).unwrap();
    for _ in 0..23 {
        step(&s);
    }
    let (_, states) = s.anim_states(i).unwrap();
    let w = |id: u32| states.iter().find(|st| st.state_id == id).map(|st| st.weight);
    let (a, b) = (w(1).unwrap(), w(2).unwrap());
    assert!((a - 0.5).abs() < 0.03 && (b - 0.5).abs() < 0.03, "weights {a} {b}");
}

#[test]
fn a_level_of_detail_made_in_the_creating_batch_takes_its_first_levels_clip() {
    let Some(s) = gpu_session() else { return };
    let m = model(&s);
    assert!(step_until(&s, |s| s.resource_status(m).unwrap() == 2));
    s.batch_begin().unwrap();
    let near = instance(&s, m, instance_flags::VISIBLE);
    let far = instance(&s, m, instance_flags::VISIBLE);
    s.scene_command(SceneCommand::Anim { handle: near, op: AnimOp::Play(play(3, 0, g::AnimationLoopMode::Loop)) }).unwrap();
    let lod = s
        .create(HandleKind::Lod, |h| Command::Scene(Box::new(SceneCommand::LodCreate { handle: h, world: Mat4::from_translation(Vec3::new(0.0, 0.0, -4.0)), levels: vec![(vec![near], 10.0), (vec![far], 60.0)], fade_band: 0.0, hysteresis: 1.0, never_cull: false })))
        .unwrap();
    s.batch_commit().unwrap();
    for _ in 0..3 {
        step(&s);
    }
    let (_, states) = s.anim_states(near).unwrap();
    assert_eq!(states.len(), 1, "the first level's clip plays on the level-of-detail instance");
    assert_eq!(states[0].state_id, 3);
    assert!(s.anim_states(far).unwrap().1.is_empty(), "the other level stands for nothing");
    let stats = s.shared().tables.lock().unwrap().stats;
    assert_eq!(stats.instances, 1, "one scene instance draws the pair");
    s.destroy(lod).unwrap();
    step(&s);
    assert_eq!(s.shared().tables.lock().unwrap().stats.instances, 0);
}

#[test]
fn destroying_a_model_takes_its_instances_and_meshes_draw_with_their_materials() {
    let Some(s) = gpu_session() else { return };
    let m = model(&s);
    let i = instance(&s, m, instance_flags::VISIBLE);
    assert!(step_until(&s, |s| s.resource_status(m).unwrap() == 2));
    assert_eq!(s.shared().tables.lock().unwrap().stats.instances, 1);
    s.destroy(m).unwrap();
    step(&s);
    assert_eq!(s.shared().tables.lock().unwrap().stats.instances, 0, "the model's instance went with it");
    assert!(s.anim_states(i).is_ok(), "the instance's handle stays valid until the application destroys it");
    s.destroy(i).unwrap();
    // A red cube in front of the eyes on a plain ground, under fog.
    let mesh = s.create(HandleKind::Mesh, |h| Command::Scene(Box::new(SceneCommand::MeshCreate { handle: h, data: Box::new(g::MeshShapes::cube(1.0, None)) }))).unwrap();
    let spec = codebrix_hmd_session::scene::MaterialSpec { material: g::LitMaterial::new(g::Color4::new(0.9, 0.1, 0.1, 1.0)), texture: None };
    let mat = s.create(HandleKind::Material, |h| Command::Scene(Box::new(SceneCommand::MaterialCreate { handle: h, spec }))).unwrap();
    let head = s.latest_frame().expect("a frame").head_world.position;
    s.create(HandleKind::MeshInstance, |h| Command::Scene(Box::new(SceneCommand::MeshInstanceCreate { handle: h, mesh, material: mat, world: Mat4::from_translation(head + Vec3::new(0.0, 0.0, -2.0)), flags: 1 }))).unwrap();
    s.scene_command(SceneCommand::Fog(g::Fog { color: Vec3::new(0.2, 0.3, 0.4), start: 10.0, end: 50.0, max_amount: 1.0 })).unwrap();
    step(&s);
    step(&s);
    let (w, h, pixels) = s.capture_eyes(0).unwrap();
    let centre = ((h / 2 * w + w / 2) * 4) as usize;
    let px = &pixels[centre..centre + 4];
    assert!(px[0] > 100 && px[1] < 60 && px[2] < 60, "the red cube is in the middle of the left eye: {px:?}");
    assert_eq!(s.resource_status(mesh).unwrap(), 2);
    assert_eq!(s.resource_status(mat).unwrap(), 2);
    let _ = Vec4::ONE;
}

#[test]
fn a_text_panel_and_a_texture_and_a_ground_become_ready() {
    let Some(s) = gpu_session() else { return };
    let tex = s
        .create(HandleKind::Texture, |h| Command::Scene(Box::new(SceneCommand::TextureCreate { handle: h, width: 2, height: 2, pixels: Arc::from(vec![255u8; 16]), srgb: true, mipmaps: true, label: None, prepared: None })))
        .unwrap();
    let spec = codebrix_hmd_session::scene::GroundSpec {
        center: g::glam::Vec2::ZERO,
        size: 0.0,
        height: 0.0,
        primary: codebrix_hmd_session::scene::GroundMaterialSpec { base_color: Some(tex), normal: None, arm: None, tile_size: 1.0, tint: Vec3::ONE },
        secondary: None,
        patch_size: 8.0,
    };
    let ground = s.create(HandleKind::Ground, |h| Command::Scene(Box::new(SceneCommand::GroundCreate { handle: h, spec }))).unwrap();
    s.scene_command(SceneCommand::GroundUse(Some(ground))).unwrap();
    let panel = s.panel_create(codebrix_hmd_runtime::PanelPlacement::head(1.0, 0.0, g::glam::Vec2::new(0.4, 0.1))).unwrap();
    let image = codebrix_hmd_session::fonts::render_text(&codebrix_hmd_session::fonts::FontRef::Dot, "HELLO", &codebrix_hmd_session::fonts::TextStyle { letter_height: 14.0, ..Default::default() });
    s.command(Command::PanelText { handle: panel, image, flash_rate: 0.0 }).unwrap();
    step(&s);
    for h in [tex, ground, panel] {
        assert_eq!(s.resource_status(h).unwrap(), 2, "{h:?} ready");
    }
    assert!(s.poll_events(256).iter().all(|e| e.kind != EventKind::GraphicsError), "no GPU errors");
}
