//! The forest game's placeholder world built as mesh instances (see placeholder_proof.rs for the
//! mapping of the box renderer's look onto the scene's lit materials).

use std::collections::HashMap;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{Color4, Fog, GroundMaterial, GroundSettings, LitMaterial, Lighting, MeshShapes, Scene, SkyMode, SkySettings, ToneMapOperator};

use super::forest::{Forest, forest_boxes, forest_environment};

/// The box renderer's fixed light, towards the light (unit length to 0.1 %).
const BOX_LIGHT: Vec3 = Vec3::new(0.37, 0.86, 0.35);

pub fn build_placeholder_forest(scene: &mut Scene, seed: u64) -> usize {
    let env = forest_environment();
    let v = |c: [f32; 3]| Vec3::from_array(c);
    scene.set_lighting(Lighting { sun_direction: -BOX_LIGHT, sun_color: Vec3::splat(0.68), sky_ambient: Vec3::splat(0.32), ground_ambient: Vec3::splat(0.32), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: v(env.fog_colour), start: env.fog_start, end: env.fog_end, max_amount: env.fog_max });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: v(env.sky_zenith), horizon: Some(v(env.sky_horizon)), sun_disc: false });
    scene.set_tone_mapping(ToneMapOperator::None);
    // The ground is lit by 0.68 x n.l + 0.32 = 0.905 from straight up; the box ground is unlit.
    let lit = 0.68 * BOX_LIGHT.y + 0.32;
    let ground = scene
        .create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(v(env.ground[0]) / lit), secondary: Some(GroundMaterial::color(v(env.ground[1]) / lit)), patch_size: env.ground_scale })
        .unwrap();
    scene.use_ground(Some(ground));
    let cube = scene.create_mesh(&MeshShapes::cube(1.0, None)).unwrap();
    let mut materials = HashMap::new();
    let boxes = forest_boxes(&Forest::generate(seed));
    for b in &boxes {
        let key = b.colour.map(f32::to_bits);
        let material = *materials.entry(key).or_insert_with(|| scene.create_material(&LitMaterial { specular_strength: 0.0, ..LitMaterial::new(Color4::new(b.colour[0], b.colour[1], b.colour[2], 1.0)) }).unwrap());
        scene.create_mesh_instance(cube, material, Mat4::from_scale_rotation_translation(b.size, b.rotation, b.center));
    }
    boxes.len()
}
