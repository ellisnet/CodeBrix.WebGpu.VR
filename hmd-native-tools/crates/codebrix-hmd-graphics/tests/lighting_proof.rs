//! GPU proofs of the lighting beyond the sun: local lights (point lights
//! and a spotlight) on models and the ground, and their cost against the same scene unlit by
//! them.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{Color4, Fog, GroundMaterial, GroundSettings, Lighting, LocalLight, PlayOptions, PointLight, Scene, SceneOptions, SkyMode, SkySettings, SpotLight};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, proof};

/// A dusk scene: a row of test figures on a grey ground, a dim sun and ambient.
pub fn dusk_scene(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5 {
        let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
        scene.animation(id).unwrap().play_named("sway", PlayOptions { start_time: k as f32 * 0.3, ..PlayOptions::default() }).unwrap();
    }
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.3, -0.25, 0.9), sun_color: Vec3::new(0.25, 0.2, 0.3), sky_ambient: Vec3::new(0.06, 0.07, 0.1), ground_ambient: Vec3::splat(0.03), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.05, 0.06, 0.09), start: 8.0, end: 40.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.02, 0.03, 0.08), horizon: None, sun_disc: false });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.5, 0.5, 0.48)), secondary: Some(GroundMaterial::color(Vec3::new(0.42, 0.44, 0.4))), patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    scene
}

pub fn dusk_lights() -> Vec<LocalLight> {
    vec![
        PointLight::new(Vec3::new(-1.5, 0.6, -2.8), Color4::new(1.0, 0.45, 0.15, 1.0), 1.2, 6.0).into(),
        PointLight::new(Vec3::new(0.6, 1.4, -3.4), Color4::new(0.3, 0.6, 1.0, 1.0), 1.5, 6.0).into(),
        PointLight::new(Vec3::new(2.2, 0.3, -4.5), Color4::new(0.4, 1.0, 0.4, 1.0), 1.0, 5.0).into(),
        SpotLight::new(Vec3::new(0.0, 3.0, -1.5), Vec3::new(0.0, -1.0, -0.9), Color4::WHITE, 6.0, 12.0, 0.25, 0.4).into(),
    ]
}

#[test]
fn local_lights_light_models_and_the_ground_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = dusk_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.3);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "lights-0-dusk-without-local-lights");
    proof.measure(&mut scene, "dusk scene without local lights (5 figures, ground, sky)", 1.0, 120, 1.0, |_| viewer);
    scene.set_local_lights(&dusk_lights());
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "lights-1-three-point-lights-and-a-spotlight");
    proof.measure(&mut scene, "same + 3 point lights + 1 spotlight (models and ground)", 1.0, 120, 1.0, |_| viewer);
    // Sixteen at once (the most shaded in a frame): a ring of small coloured lights.
    let ring: Vec<LocalLight> = (0..16)
        .map(|i| {
            let a = i as f32 / 16.0 * std::f32::consts::TAU;
            PointLight::new(Vec3::new(a.cos() * 2.5, 0.25, -4.0 + a.sin() * 1.5), Color4::new(0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin(), 0.8, 1.0), 0.6, 2.5).into()
        })
        .collect();
    scene.set_local_lights(&ring);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "lights-2-sixteen-point-lights");
    proof.measure(&mut scene, "same with 16 point lights", 1.0, 120, 1.0, |_| viewer);
}

/// The hemisphere ambient's up direction: a sky of red light and a ground of blue light, the sun
/// off: the ground is red; turned upside down, it and the figures' tops turn blue; turned to +X,
/// the right sides take the red. Models, meshes and the ground follow.
#[test]
fn the_ambient_hemisphere_follows_its_up_direction() {
    use codebrix_hmd_graphics::{LitMaterial, MeshShapes};
    let Some(mut proof) = proof() else { return };
    let mut scene = dusk_scene(&proof);
    let cube = scene.create_mesh(&MeshShapes::cube(0.5, None)).unwrap();
    let white = scene.create_material(&LitMaterial { specular_strength: 0.0, ..LitMaterial::new(Color4::new(0.8, 0.8, 0.8, 1.0)) }).unwrap();
    scene.create_mesh_instance(cube, white, Mat4::from_translation(Vec3::new(1.0, 1.4, -2.6)));
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.35);
    let mut look = |up: Vec3, name: &str| {
        scene.set_lighting(Lighting { sun_direction: Vec3::NEG_Y, sun_color: Vec3::ZERO, sky_ambient: Vec3::new(1.2, 0.1, 0.1), ground_ambient: Vec3::new(0.1, 0.1, 1.2), exposure: 1.0, ambient_up: up });
        proof.capture(&mut scene, 1.0, &viewer, 0.5, name);
        let (w, h) = proof.eye_size(0.5);
        // The lower middle of the left eye: the ground.
        support::mean_rgb(&proof.last_capture, w * 2, w / 4, h * 3 / 4, w / 2, h / 8)
    };
    let upright = look(Vec3::Y, "ambient-1-up-is-up");
    let flipped = look(Vec3::NEG_Y, "ambient-2-up-is-down");
    look(Vec3::X, "ambient-3-up-is-plus-x");
    eprintln!("ground mean rgb: upright {upright:?}, upside down {flipped:?}");
    // The ground faces up: the sky's red when up is up, the ground's blue when up is down.
    assert!(upright[0] > upright[2] + 10.0, "{upright:?}");
    assert!(flipped[2] > flipped[0] + 10.0, "{flipped:?}");
}
