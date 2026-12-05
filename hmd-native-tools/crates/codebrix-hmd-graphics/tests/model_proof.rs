//! Models through the whole native path: model data -> CBMD blob (the test writer) -> the
//! library's reader -> the scene's loading thread (paced upload) -> the model renderer, in both
//! eyes. Also: the blob round trip of the managed writer's own fixtures, the animation player on a
//! real instance (play, cross-fade, a once-clip's finished event, published states), levels of
//! detail, and a capture of the test figure at several times of its clips.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec3, Vec4};
use codebrix_hmd_graphics::{AnimationLoopMode, InstanceLook, LodLevel, ModelData, PlayOptions, Scene, SceneEvent, SceneOptions, UploadPace};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, placed, proof};

const FIXTURES: [&[u8]; 3] = [include_bytes!("fixtures/triangle.cbmd"), include_bytes!("fixtures/every-section.cbmd"), include_bytes!("fixtures/two-models-shared-texture.cbmd")];

/// The parts of two models that must agree after a round trip.
fn same(a: &ModelData, b: &ModelData) {
    assert_eq!(a.name, b.name);
    assert_eq!(a.vertices, b.vertices);
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.skin_vertices, b.skin_vertices);
    assert_eq!(a.meshes, b.meshes);
    assert_eq!(a.materials, b.materials);
    assert_eq!(a.default_material, b.default_material);
    assert_eq!(a.nodes, b.nodes);
    assert_eq!(a.root_nodes, b.root_nodes);
    assert_eq!(a.skins, b.skins);
    assert_eq!(a.animations, b.animations);
    assert_eq!(a.samplers, b.samplers);
    assert_eq!(a.warnings, b.warnings);
    assert_eq!(a.textures.len(), b.textures.len());
    for (x, y) in a.textures.iter().zip(&b.textures) {
        assert_eq!((&x.name, x.srgb, &x.base), (&y.name, y.srgb, &y.base));
    }
}

#[test]
fn the_test_writer_round_trips_the_managed_writers_fixtures_and_the_figure() {
    for fixture in FIXTURES {
        let models = ModelData::all_from_blob(fixture).unwrap();
        let again = ModelData::all_from_blob(&write_models(&models.iter().collect::<Vec<_>>())).unwrap();
        assert_eq!(models.len(), again.len());
        for (a, b) in models.iter().zip(&again) {
            same(a, b);
        }
    }
    let figure = figure();
    let read = ModelData::all_from_blob(&write_models(&[&figure])).unwrap();
    same(&figure, &read[0]);
    assert_eq!(read[0].find_animation("nod"), Some(2));
    // The figure's bounds over its clips hold the swaying stalk and the dipping head.
    let animated = read[0].animated_bounds();
    assert!(animated.max.x > read[0].bounds().max.x, "{animated:?}");
}

fn loaded_scene(proof: &support::Proof) -> (Scene, codebrix_hmd_graphics::ModelId) {
    let mut scene = Scene::new(&proof.gpu, SceneOptions { sample_count: 4, ..SceneOptions::default() });
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let ids = scene.load_model(blob, Some(UploadPace { bytes_per_step: 1 << 20, pause: Duration::from_millis(1) })).unwrap();
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    let events = scene.take_events();
    assert_eq!(events, vec![SceneEvent::ModelReady { model: ids[0], result: Ok(()) }]);
    (scene, ids[0])
}

#[test]
fn an_animated_model_is_drawn_in_both_eyes_at_several_times() {
    let Some(mut proof) = proof() else { return };
    let (mut scene, model) = loaded_scene(&proof);
    // Five figures in a row: the middle three play sway (each starting later), the outer ones
    // spin and stand at rest; one is tinted and highlighted.
    let mut instances = Vec::new();
    for k in 0..5 {
        let id = scene.create_instance(model, placed(Vec3::new(-1.6 + 0.8 * k as f32, 0.0, -3.0), 0.0, Vec3::ONE));
        instances.push(id);
    }
    for (k, id) in instances.iter().enumerate().skip(1).take(3) {
        scene.animation(*id).unwrap().play_named("sway", PlayOptions { start_time: k as f32 * 0.5, ..PlayOptions::default() }).unwrap();
    }
    scene.animation(instances[0]).unwrap().play_named("spin", PlayOptions::default()).unwrap();
    scene.set_instance_look(instances[4], InstanceLook { tint: Vec4::new(0.6, 0.6, 1.0, 1.0), highlight: Vec3::new(0.5, 0.45, 0.0) });
    // The second figure without its head (node 6, and with it the gem, node 8, its child).
    assert!(scene.set_node_visible(instances[1], 6, false));
    assert!(!scene.is_node_visible(instances[1], 6) && scene.is_node_visible(instances[1], 8));
    let viewer = head(Vec3::new(0.0, 1.3, 0.0), 0.0, -0.15);
    for (i, t) in [0.0, 0.5, 1.0, 1.5].into_iter().enumerate() {
        proof.capture(&mut scene, t, &viewer, 0.7, &format!("model-{}-figures-at-{t:.1}s", i + 1));
    }
    let stats = scene.stats();
    assert_eq!(stats.instances_drawn, 5);
    assert_eq!(stats.instances_animated, 4);
    proof.measure(&mut scene, "test figures: 5 instances, 4 animated (skinned + node), PBR, 4x MSAA", 1.5, 120, 1.0, |_| viewer);
}

#[test]
fn the_player_cross_fades_reports_a_finished_once_clip_and_publishes_its_states() {
    let Some(mut proof) = proof() else { return };
    let (mut scene, model) = loaded_scene(&proof);
    let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(0.0, 0.0, -3.0)));
    let viewer = head(Vec3::new(0.0, 1.3, 0.0), 0.0, -0.15);
    scene.animation(id).unwrap().play_named("sway", PlayOptions::default()).unwrap();
    proof.frame(&mut scene, 0.0, &viewer, 0.5);
    proof.frame(&mut scene, 1.0, &viewer, 0.5);
    let nod = scene.animation(id).unwrap().cross_fade_named("nod", 0.25, PlayOptions { loop_mode: AnimationLoopMode::Once, state_id: Some(77), ..PlayOptions::default() }).unwrap().id();
    assert_eq!(nod, 77);
    proof.frame(&mut scene, 1.125, &viewer, 0.5);
    let states = scene.animation_snapshot(id);
    assert_eq!(states.len(), 2, "both fade: {states:?}");
    let fading_in = states.iter().find(|s| s.id == 77).unwrap();
    assert!((fading_in.weight - 0.5).abs() < 1e-3 && fading_in.is_fading, "{fading_in:?}");
    proof.frame(&mut scene, 1.5, &viewer, 0.5);
    assert_eq!(scene.animation_snapshot(id).len(), 1, "the faded-out clip has stopped");
    assert!(scene.take_events().is_empty());
    proof.frame(&mut scene, 2.25, &viewer, 0.5);
    let events = scene.take_events();
    assert_eq!(events, vec![SceneEvent::ClipFinished { instance: id, state: 77, clip: 2 }]);
    let held = scene.animation_snapshot(id);
    assert!(held[0].is_finished && (held[0].time - 1.0).abs() < 1e-5, "{held:?}");
    // The head (node 6) is back at its rest place at the end of "nod".
    let head_world = scene.node_world_matrix(id, 6).unwrap().transform_point3(Vec3::ZERO);
    assert!((head_world - Vec3::new(0.0, 0.1 + 0.9 + 0.35, -3.0)).length() < 1e-3, "{head_world}");
}

#[test]
fn levels_of_detail_switch_with_distance() {
    let Some(mut proof) = proof() else { return };
    let (mut scene, near) = loaded_scene(&proof);
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let far = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    let lod = scene.create_lod_model(&[LodLevel { model: near, max_distance: 6.0 }, LodLevel { model: far, max_distance: 20.0 }], 1.0).unwrap();
    for z in [3.0, 10.0, 30.0] {
        scene.create_instance(lod, Mat4::from_rotation_translation(Quat::IDENTITY, Vec3::new(0.0, 0.0, -z)));
    }
    let viewer = head(Vec3::new(0.0, 1.3, 0.0), 0.0, 0.0);
    proof.frame(&mut scene, 0.0, &viewer, 0.5);
    let stats = scene.stats();
    assert_eq!((stats.lod_near, stats.lod_far, stats.instances_too_far), (1, 1, 1), "{stats:?}");
}
