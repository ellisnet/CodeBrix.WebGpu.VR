//! GPU proof of the advanced model features: animated MORPH TARGETS, per-slot
//! texture transforms and TEXCOORD_1, a skin of MORE THAN 255 JOINTS, MIRRORED instances, POSE
//! OVERRIDES, and RAY CASTS against instances. The model (tests/support/features.rs) goes the whole
//! path: model data -> CBMD (test writer) -> reader -> loading thread -> renderer.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec3};
use codebrix_hmd_graphics::{ModelData, ModelTextureKind, NodeTransform, PlayOptions, RayTarget, Scene, SceneOptions};
use support::cbmd_writer::write_models;
use support::features::features_model;
use support::{head, proof};

#[test]
fn the_features_model_round_trips_through_the_blob() {
    let model = features_model();
    let read = ModelData::all_from_blob(&write_models(&[&model])).unwrap();
    assert_eq!(read[0].skins[0].joints.len(), 300);
    assert_eq!(read[0].skin_vertices.iter().map(|s| s.joints[0]).max(), Some(299));
    assert_eq!(read[0].meshes[0].primitives[0].morph_targets.len(), 2);
    assert!(read[0].meshes[1].primitives[0].has_tex_coord1);
    assert_eq!(read[0].materials[1].emissive_texture.tex_coord, 1);
}

#[test]
fn the_later_model_features_are_drawn_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions { sample_count: 4, ..SceneOptions::default() });
    let blob: Arc<[u8]> = write_models(&[&features_model()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    // Row 1 (back, at rest): the model as it is. Row 2 (front): breathing and leaning, the arm
    // mirrored (x scale -1) and its root turned by a pose override.
    let rest = scene.create_instance(model, Mat4::from_translation(Vec3::new(0.0, 0.0, -4.2)));
    let moving = scene.create_instance(model, Mat4::from_translation(Vec3::new(0.0, -0.9, -3.4)));
    let mirrored = scene.create_instance(model, Mat4::from_scale_rotation_translation(Vec3::new(-1.0, 1.0, 1.0), Quat::IDENTITY, Vec3::new(0.0, -0.9, -2.6)));
    scene.animation(moving).unwrap().play_named("breathe", PlayOptions::default()).unwrap();
    scene.animation(moving).unwrap().blend_named("lean", 1.0, PlayOptions { layer: 1, ..PlayOptions::default() }).unwrap();
    assert!(scene.set_pose_override(mirrored, 4, NodeTransform::new(Vec3::new(1.4, 0.6, 0.0), Quat::from_rotation_z(-0.5), Vec3::ONE)));
    // The second instance's plate: its base colour slot tiled 8 x 8 instead of 4 x 4 (the
    // model's material changes for every instance - that is the C# call's meaning).
    let viewer = head(Vec3::new(0.0, 0.8, 0.0), 0.0, -0.25);
    // The first frame starts the clips' clock (time 0); the capture is 1 s of clip time later,
    // where "breathe" has both targets at weight 1 and "lean" is at its widest.
    proof.frame(&mut scene, 0.0, &viewer, 0.5);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "features-1-morph-uv1-wide-skin-mirror-override");
    assert!(scene.set_material_texture_transform(model, 1, ModelTextureKind::BaseColor, [8.0, 0.0, 0.0, 8.0, 0.0, 0.0]));
    proof.capture(&mut scene, 1.5, &viewer, 0.7, "features-2-plate-base-retiled-8x8");
    let stats = scene.stats();
    assert_eq!(stats.instances_drawn, 3);
    // Ray casts: straight ahead from the eyes hits the nearest row's bounds first; the rest row
    // is behind it; a ray to the sky hits nothing.
    let hit = scene.ray_cast(Vec3::new(0.0, 0.2, 0.0), Vec3::NEG_Z, 100.0).unwrap();
    assert_eq!(hit.target, RayTarget::Instance(mirrored));
    assert!((hit.distance - 2.6).abs() < 0.2, "{hit:?}");
    assert!(scene.ray_cast(Vec3::new(0.0, 0.2, 0.0), Vec3::Y, 100.0).is_none());
    assert!(scene.ray_cast(Vec3::new(0.0, 0.2, 0.0), Vec3::NEG_Z, 1.0).is_none(), "beyond the maximum distance");
    let _ = rest;
    proof.measure(&mut scene, "advanced model features: 3 instances (morph x2 targets, slot UVs + TEXCOORD_1, 300-joint skin, mirrored, override), 4x MSAA", 1.5, 120, 1.0, |_| viewer);
}

#[test]
fn morph_weights_deform_by_default_and_by_the_player() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let mut model = features_model();
    // The blob's node gives default weights: full shear, no bulge.
    model.nodes[1].default_morph_weights = vec![0.0, 1.0];
    let blob: Arc<[u8]> = write_models(&[&model]).into();
    let id = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    let a = scene.create_instance(id, Mat4::from_translation(Vec3::new(1.5, -0.6, -2.0)));
    let b = scene.create_instance(id, Mat4::from_translation(Vec3::new(2.5, -0.6, -2.0)));
    scene.animation(b).unwrap().play_named("breathe", PlayOptions::default()).unwrap();
    scene.animation(b).unwrap().blend_named("lean", 1.0, PlayOptions { layer: 1, ..PlayOptions::default() }).unwrap();
    let _ = a;
    let viewer = head(Vec3::new(0.0, 0.8, 0.0), 0.0, -0.3);
    proof.frame(&mut scene, 0.0, &viewer, 0.5);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "features-3-morph-default-shear-and-played");
}

/// The two blended-part quality settings: a figure whose head is double-sided glass, drawn with
/// two passes (back faces then front) and with one; then sorted by the rest pose instead of the
/// current pose. One pass shows the head's far side in triangle order (a visible difference);
/// sorting by the rest pose changes nothing for parts that do not cross each other.
#[test]
fn blended_double_sided_parts_follow_the_quality_settings() {
    use codebrix_hmd_graphics::{MaterialAlphaMode, QualitySettings};
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions { sample_count: 4, ..SceneOptions::default() });
    let mut glass = support::figure::figure();
    let head = &mut glass.materials[1];
    head.alpha_mode = MaterialAlphaMode::Blend;
    head.double_sided = true;
    head.base_color_factor.w = 0.45;
    let blob: Arc<[u8]> = write_models(&[&glass]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..3 {
        let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(-0.8 + 0.8 * k as f32, 0.0, -2.4 - 0.4 * k as f32)));
        scene.animation(id).unwrap().play_named("sway", PlayOptions { start_time: k as f32 * 0.4, ..PlayOptions::default() }).unwrap();
    }
    let viewer = head_pose();
    proof.frame(&mut scene, 0.0, &viewer, 0.7);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "features-6-glass-heads-two-passes");
    let two = proof.last_capture.clone();
    let draws_two = scene.stats().draw_calls_per_eye;
    scene.set_quality(QualitySettings { two_pass_double_sided: false, ..QualitySettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "features-7-glass-heads-one-pass");
    let one = proof.last_capture.clone();
    let draws_one = scene.stats().draw_calls_per_eye;
    assert_eq!(draws_two, draws_one + 3, "one pass: one draw less for each of the three glass heads ({draws_two} / {draws_one})");
    let differing = two.chunks(3).zip(one.chunks(3)).filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2)).count();
    assert!(differing > 0, "one pass draws the far side differently");
    scene.set_quality(QualitySettings { sort_blended_by_current_pose: false, ..QualitySettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "features-8-glass-heads-sorted-by-rest-pose");
    let rest_sorted = proof.last_capture.clone();
    let largest = two.iter().zip(rest_sorted.iter()).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    eprintln!("one pass: {differing} pixels differ from two passes; sorted by the rest pose: largest difference {largest}");
    assert!(largest <= 2, "separate heads sort the same by either pose");
}

fn head_pose() -> support::Pose {
    head(Vec3::new(0.0, 1.0, 0.0), 0.0, -0.2)
}
