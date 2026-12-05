//! GPU proof with the forest game's REAL models: its trees (level-of-detail pairs, skinned wind
//! clips), forest-floor details, animals, the Avian and its PBR ground, built as the C# model
//! visuals of samples/ForestGame build them, for the game's own forest (seed 7), seen from the start.
//!
//! THE BLOBS come from outside the repository: the models are glTF files, and glTF is parsed
//! only on the managed side, so this proof reads CBMD blobs made from the game's assets by a
//! converter kept OUT of the repository (it drives a Rust glTF loader with this crate's test CBMD
//! writer). Point `CODEBRIX_HMD_MODEL_BLOBS` at the folder of blobs (and the
//! ground textures as raw `.rgba`); without it the proof prints SKIPPED and passes.
//!
//! Compare `forest-models-1-start-seed7.png` with the game's own headless capture of the same
//! seed (`ForestGame --headless --gpu --seed 7 --captures DIR`, its first frames).

mod support;

use codebrix_hmd_graphics::glam::Vec3;
use support::forest_models::{blob_dir, forest_scene};
use support::{head, proof};

#[test]
fn the_games_forest_is_drawn_with_its_real_models() {
    let Some(dir) = blob_dir() else { return };
    let Some(mut proof) = proof() else { return };
    let mut scene = forest_scene(&proof, &dir);
    let start = head(Vec3::new(0.0, 1.6, 0.0), 0.0, 0.0);
    proof.capture(&mut scene, 5.0, &start, 0.7, "forest-models-1-start-seed7");
    let walking = head(Vec3::new(3.0, 1.6, -9.0), 0.4, -0.12);
    proof.capture(&mut scene, 6.0, &walking, 0.7, "forest-models-2-among-the-trees-seed7");
    let stats = scene.stats();
    eprintln!("{stats:?}");
    assert!(stats.instances_drawn > 20 && stats.instances_animated > 5, "{stats:?}");
    proof.measure(&mut scene, "forest with the game's models (seed 7, start, render scale 1.0, mask on, game quality)", 5.0, 180, 1.0, |_| start);
    proof.measure(&mut scene, "forest with the game's models (seed 7, start, render scale 0.75)", 5.0, 180, 0.75, |_| start);
}
