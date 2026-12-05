//! GPU proof: the forest game's placeholder world, built the way the C# placeholder visuals of
//! samples/ForestGame build it - boxes as mesh instances of one cube mesh, a lit material per colour, the scene's
//! lighting, fog, sky and an endless two-colour ground - for the game's own forest (seed 7) seen
//! from the start (the middle of the start clearing, looking north, eyes 1.6 m up). Compare the
//! capture `placeholder-1-start-seed7.png` with the game's own headless capture of the same seed
//! (`ForestGame --headless --gpu --placeholder-visuals --seed 7 --captures DIR`, its first frames).
//!
//! THE LOOK IS MAPPED, not copied: the runtime's box renderer shades a box with a fixed light,
//! `colour * (0.32 + 0.68 * max(n.l, 0) + 0.08 * n.x)`; the scene's lit material is Blinn-Phong
//! with a sun and an ambient, so the proof sets the sun to the box renderer's light direction with
//! colour 0.68, the ambient to 0.32, no specular, no tone curve, and the sky's horizon and zenith,
//! the fog and the two ground colours to the forest level's environment. Not reproduced: the
//! box renderer's small `0.08 * n.x` term, its linear (not smoothstep) fog ramp, and its ground's
//! fine noise; the scene's ground is lit (the proof divides its colours by the light it gets).

mod support;

use codebrix_hmd_graphics::glam::Vec3;
use codebrix_hmd_graphics::{Scene, SceneOptions};
use support::placeholder::build_placeholder_forest;
use support::{head, proof};

#[test]
fn the_placeholder_forest_is_drawn_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let count = build_placeholder_forest(&mut scene, 7);
    let start = head(Vec3::new(0.0, 1.6, 0.0), 0.0, 0.0);
    proof.capture(&mut scene, 0.0, &start, 0.7, "placeholder-1-start-seed7");
    let walking = head(Vec3::new(3.0, 1.6, -9.0), 0.4, -0.12);
    proof.capture(&mut scene, 1.0, &walking, 0.7, "placeholder-2-among-the-trees-seed7");
    let stats = scene.stats();
    assert!(stats.meshes_drawn > 50 && (stats.meshes_drawn as usize) < count, "culling leaves out what neither eye sees: {} of {count}", stats.meshes_drawn);
    proof.measure(&mut scene, &format!("placeholder forest: {count} boxes (mesh instances), lit, fogged, endless 2-colour ground, sky"), 0.0, 180, 1.0, |i| head(Vec3::new(0.0, 1.6, -(i as f32) * 0.05), i as f32 * 0.01, 0.0));
}
