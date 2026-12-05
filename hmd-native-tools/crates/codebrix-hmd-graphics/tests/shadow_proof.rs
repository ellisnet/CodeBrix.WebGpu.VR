//! GPU proofs of shadows: the sun's cascades fitted to both eyes, cast by
//! models and lit meshes onto models, meshes and the ground; a spotlight's shadow; and the cost of
//! each against the same scene without shadows.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec2, Vec3};
use codebrix_hmd_graphics::{Color4, Fog, GroundMaterial, GroundSettings, LitMaterial, Lighting, MeshShapes, PlayOptions, Scene, SceneOptions, ShadowSettings, SkyMode, SkySettings, SpotLight};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::placeholder::build_placeholder_forest;
use support::{head, proof};

/// A sunny afternoon: five test figures (models) and, as lit meshes, a wall, a pillar and a
/// leaning plank, on a light ground; a low sun from the right and behind.
fn sunny_scene(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5 {
        let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
        scene.animation(id).unwrap().play_named("sway", PlayOptions { start_time: k as f32 * 0.3, ..PlayOptions::default() }).unwrap();
    }
    let cube = scene.create_mesh(&MeshShapes::cube(1.0, None)).unwrap();
    let stone = scene.create_material(&LitMaterial { specular_strength: 0.1, ..LitMaterial::new(Color4::new(0.75, 0.7, 0.62, 1.0)) }).unwrap();
    let wood = scene.create_material(&LitMaterial { specular_strength: 0.05, ..LitMaterial::new(Color4::new(0.55, 0.36, 0.2, 1.0)) }).unwrap();
    scene.create_mesh_instance(cube, stone, Mat4::from_scale_rotation_translation(Vec3::new(3.0, 1.2, 0.25), Quat::IDENTITY, Vec3::new(0.5, 0.6, -6.5)));
    scene.create_mesh_instance(cube, stone, Mat4::from_scale_rotation_translation(Vec3::new(0.4, 2.4, 0.4), Quat::IDENTITY, Vec3::new(2.6, 1.2, -2.6)));
    scene.create_mesh_instance(cube, wood, Mat4::from_scale_rotation_translation(Vec3::new(2.2, 0.06, 0.5), Quat::from_rotation_z(0.35), Vec3::new(-2.2, 0.5, -2.4)));
    scene.set_lighting(Lighting { sun_direction: Vec3::new(-0.55, -0.55, 0.35), sun_color: Vec3::new(2.6, 2.45, 2.2), sky_ambient: Vec3::new(0.32, 0.38, 0.5), ground_ambient: Vec3::splat(0.18), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.62, 0.7, 0.8), start: 20.0, end: 120.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.25, 0.42, 0.75), horizon: None, sun_disc: true });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.5, 0.52, 0.42)), secondary: Some(GroundMaterial::color(Vec3::new(0.45, 0.48, 0.38))), patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    scene
}

#[test]
fn the_sun_casts_shadows_from_models_and_meshes_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = sunny_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.35);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-0-sunny-without-shadows");
    proof.measure(&mut scene, "sunny scene without shadows (5 figures, 3 lit meshes, ground, sky)", 1.0, 120, 1.0, |_| viewer);
    scene.set_shadows(ShadowSettings { sun: true, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-1-sun-3-cascades-2048");
    proof.measure(&mut scene, "same + sun shadows: 3 cascades over 30 m, 2048 texels, 2x2 filtering", 1.0, 120, 1.0, |_| viewer);
    scene.set_shadows(ShadowSettings { sun: true, sun_cascades: 2, map_size: 1024, softness: 1, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-2-sun-2-cascades-1024-hard");
    proof.measure(&mut scene, "same, cheap shadows: 2 cascades, 1024 texels, 1 sample", 1.0, 120, 1.0, |_| viewer);
    // Looking down at the figures' feet from close by: the nearest cascade's detail.
    scene.set_shadows(ShadowSettings { sun: true, softness: 3, ..ShadowSettings::default() });
    let close = head(Vec3::new(-0.5, 1.3, -1.6), 0.15, -0.75);
    proof.capture(&mut scene, 1.0, &close, 0.7, "shadows-3-close-up-soft-3x3");
}

/// The sun shadow's strength, region, split weight and cascade blend: a half-strength shadow is
/// half as dark; a region that ends left of the figures leaves their shadows out; a blend band
/// draws the same scene with no shadow lost.
#[test]
fn the_sun_shadow_follows_its_strength_region_and_blend() {
    let Some(mut proof) = proof() else { return };
    let mut scene = sunny_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.35);
    let mean = |proof: &support::Proof| {
        let rgb = &proof.last_capture;
        rgb.iter().map(|v| f64::from(*v)).sum::<f64>() / rgb.len() as f64
    };
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9a-none");
    let lit = mean(&proof);
    scene.set_shadows(ShadowSettings { sun: true, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9b-full-strength");
    let full = mean(&proof);
    scene.set_shadows(ShadowSettings { sun: true, sun_strength: 0.5, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9c-half-strength");
    let half = mean(&proof);
    eprintln!("mean picture value: no shadow {lit:.2}, full {full:.2}, half {half:.2}");
    assert!(full < lit - 1.0, "the shadows darken the picture");
    // Half the sun's light is taken in the shadow; on the picture that is well under half the
    // darkening, because the tone curve compresses the bright sunlit ground (0.22 measured).
    let share = (lit - half) / (lit - full);
    assert!((0.1..0.9).contains(&share), "half strength darkens {share:.2} of the full shadow's darkening");
    scene.set_shadows(ShadowSettings { sun: true, sun_strength: 0.0, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9d-zero-strength");
    assert!((mean(&proof) - lit).abs() < 0.05, "strength 0: no shadow at all");
    // A region ending at x = -1: everything right of it is outside, so most shadows go.
    scene.set_shadows(ShadowSettings { sun: true, sun_region: Some((Vec3::new(-20.0, -5.0, -20.0), Vec3::new(-1.0, 10.0, 5.0))), ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9e-region-left-only");
    let region = mean(&proof);
    assert!(region > full + 0.5 && region < lit - 0.05, "a region keeps some shadows (left) and drops others: {region:.2}");
    // One cascade over a region: one map over the whole box.
    scene.set_shadows(ShadowSettings { sun: true, sun_cascades: 1, sun_region: Some((Vec3::new(-8.0, -1.0, -12.0), Vec3::new(8.0, 6.0, 4.0))), ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9f-one-map-over-the-region");
    let one_map = mean(&proof);
    assert!((one_map - full).abs() < 1.5, "one map over the region draws the same shadows: {one_map:.2} against {full:.2}");
    // Blend band 0.3 and an equal-steps split: the same shadows, cut elsewhere.
    scene.set_shadows(ShadowSettings { sun: true, split_weight: 0.0, cascade_blend: 0.3, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-9g-uniform-split-blend-0.3");
    let blended = mean(&proof);
    assert!((blended - full).abs() < 1.5, "blending loses no shadow: {blended:.2} against {full:.2}");
    proof.measure(&mut scene, "sunny scene, sun shadows with a 0.3 blend band (two maps read in each band)", 1.0, 120, 1.0, |_| viewer);
}

#[test]
fn a_spotlight_casts_its_shadow() {
    let Some(mut proof) = proof() else { return };
    let mut scene = sunny_scene(&proof);
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.3, -0.25, 0.9), sun_color: Vec3::new(0.05, 0.04, 0.06), sky_ambient: Vec3::new(0.05, 0.06, 0.09), ground_ambient: Vec3::splat(0.03), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.05, 0.06, 0.09), start: 8.0, end: 40.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.02, 0.03, 0.08), horizon: None, sun_disc: false });
    let spot = SpotLight { casts_shadows: true, ..SpotLight::new(Vec3::new(1.5, 3.2, -0.8), Vec3::new(-0.45, -1.0, -0.75), Color4::new(1.0, 0.92, 0.8, 1.0), 14.0, 14.0, 0.35, 0.6) };
    scene.set_local_lights(&[spot.into()]);
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.35);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-4-spotlight-without-shadow");
    scene.set_shadows(ShadowSettings { spots: true, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "shadows-5-spotlight-with-shadow");
    scene.set_shadows(ShadowSettings::default());
    proof.measure(&mut scene, "night scene, 1 spotlight, no shadow", 1.0, 120, 1.0, |_| viewer);
    scene.set_shadows(ShadowSettings { spots: true, ..ShadowSettings::default() });
    proof.measure(&mut scene, "same, the spotlight casts shadows (2048 texels, 2x2)", 1.0, 120, 1.0, |_| viewer);
}

#[test]
fn the_placeholder_forest_with_sun_shadows() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let count = build_placeholder_forest(&mut scene, 7);
    let start = head(Vec3::new(0.0, 1.6, 0.0), 0.0, 0.0);
    let walk = |i: usize| head(Vec3::new(0.0, 1.6, -(i as f32) * 0.05), i as f32 * 0.01, 0.0);
    proof.measure(&mut scene, &format!("placeholder forest ({count} boxes) without shadows"), 0.0, 120, 1.0, walk);
    scene.set_shadows(ShadowSettings { sun: true, ..ShadowSettings::default() });
    proof.capture(&mut scene, 0.0, &start, 0.7, "shadows-6-placeholder-forest-seed7");
    let walking = head(Vec3::new(3.0, 1.6, -9.0), 0.4, -0.12);
    proof.capture(&mut scene, 1.0, &walking, 0.7, "shadows-7-placeholder-among-the-trees");
    proof.measure(&mut scene, &format!("placeholder forest ({count} boxes) + sun shadows, 3 cascades, 2048"), 0.0, 120, 1.0, walk);
    scene.set_shadows(ShadowSettings { sun: true, sun_cascades: 2, sun_distance: 20.0, map_size: 1024, softness: 1, ..ShadowSettings::default() });
    proof.capture(&mut scene, 1.0, &walking, 0.7, "shadows-8-placeholder-cheap-shadows");
    proof.measure(&mut scene, &format!("placeholder forest ({count} boxes) + cheap sun shadows: 2 cascades over 20 m, 1024, 1 sample"), 0.0, 120, 1.0, walk);
}
