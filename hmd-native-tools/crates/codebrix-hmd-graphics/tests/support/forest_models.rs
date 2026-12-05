//! The forest game's forest with its REAL models (trees with level-of-detail pairs and wind clips,
//! forest-floor details, animals, the Avian, the PBR ground), built as the C# model visuals of
//! samples/ForestGame build it, for seed 7 - shared by the proofs that need it. The CBMD blobs come from
//! outside the repository (`CODEBRIX_HMD_MODEL_BLOBS`, see forest_models_proof.rs).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec2, Vec3};
use codebrix_hmd_graphics::{Fog, GroundMaterial, GroundSettings, Lighting, LodLevel, ModelId, PlayOptions, QualitySettings, Scene, SceneOptions, SkyMode, SkySettings, TextureOptions, UploadPace};
use super::Proof;
use super::forest::{DetailKind, Forest, Rng, TreeKind, forest_environment};

pub fn blob_dir() -> Option<PathBuf> {
    match std::env::var("CODEBRIX_HMD_MODEL_BLOBS") {
        Ok(d) if !d.is_empty() => Some(PathBuf::from(d)),
        _ => {
            eprintln!("SKIPPED: CODEBRIX_HMD_MODEL_BLOBS is not set (the folder of CBMD blobs made from the game's assets)");
            None
        }
    }
}

const TREES: [(TreeKind, &[&str]); 4] = [
    (TreeKind::DouglasFir, &["douglas_fir_05", "douglas_fir_15", "western_hemlock_09", "western_hemlock_22"]),
    (TreeKind::RedCedar, &["western_redcedar_05", "western_redcedar_15"]),
    (TreeKind::BigleafMaple, &["bigleaf_maple_02", "bigleaf_maple_05"]),
    (TreeKind::RedAlder, &["red_alder_02", "red_alder_05"]),
];
const DETAILS: [(DetailKind, &[&str]); 4] = [
    (DetailKind::Boulder, &["mossy_boulder_01", "mossy_boulder_02", "mossy_boulder_03"]),
    (DetailKind::Log, &["fallen_cedar_log_01", "fallen_cedar_log_02"]),
    (DetailKind::Stump, &["cedar_stump_01", "cedar_stump_02"]),
    (DetailKind::Fern, &["swordfern_clump_01", "swordfern_clump_03", "swordfern_clump_05"]),
];

/// Loads a blob on the scene's loading thread (paced as the game paces its temple).
pub fn load(scene: &mut Scene, dir: &std::path::Path, name: &str) -> Vec<ModelId> {
    let bytes: Arc<[u8]> = std::fs::read(dir.join(format!("{name}.cbmd"))).unwrap_or_else(|e| panic!("{name}.cbmd: {e}")).into();
    scene.load_model(bytes, Some(UploadPace { bytes_per_step: 4 << 20, pause: Duration::from_millis(1) })).unwrap()
}

pub fn texture(scene: &mut Scene, dir: &std::path::Path, name: &str, srgb: bool) -> codebrix_hmd_graphics::TextureId {
    let bytes = std::fs::read(dir.join(format!("{name}.rgba"))).unwrap();
    let (w, h) = (u32::from_le_bytes(bytes[0..4].try_into().unwrap()), u32::from_le_bytes(bytes[4..8].try_into().unwrap()));
    scene.create_texture(w, h, &bytes[8..], &TextureOptions { srgb, ..TextureOptions::default() }).unwrap()
}

/// The forest of seed 7 with the game's models, lighting, fog, sky, quality and ground, as the
/// game shows it (the eye masks set from the headset's optics).
pub fn forest_scene(proof: &Proof, dir: &std::path::Path) -> Scene {
    // The game's renderer settings: one sample, anisotropy 2, the hidden-area mask.
    let mut scene = Scene::new(&proof.gpu, SceneOptions { max_anisotropy: 2, ..SceneOptions::default() });
    proof.set_masks(&mut scene);
    let begun = std::time::Instant::now();
    let mut trees = Vec::new();
    for (kind, names) in TREES {
        let pairs: Vec<_> = names.iter().map(|n| load(&mut scene, &dir, n)).collect();
        trees.push((kind, pairs));
    }
    let mut details = Vec::new();
    for (kind, names) in DETAILS {
        details.push((kind, names.iter().map(|n| load(&mut scene, &dir, n)[0]).collect::<Vec<_>>()));
    }
    let animals: Vec<ModelId> = ["animal-bunny", "animal-raccoon", "animal-fox"].iter().map(|n| load(&mut scene, &dir, n)[0]).collect();
    let avian = load(&mut scene, &dir, "avian")[0];
    assert!(scene.wait_for_loads(Duration::from_secs(120)), "the models load");
    let events = scene.take_events();
    assert!(events.iter().all(|e| matches!(e, codebrix_hmd_graphics::SceneEvent::ModelReady { result: Ok(()), .. })), "{events:?}");
    eprintln!("loaded {} models in {:.1} s (paced, on the loading thread)", events.len(), begun.elapsed().as_secs_f64());

    // Level of detail as the game: near model to 15 m, the distant one beyond (3 m band);
    // trees drawn to 35 m (the fog is complete there), details to 30 m, ferns to 15 m.
    let tree_lods: Vec<(TreeKind, Vec<ModelId>)> = trees
        .iter()
        .map(|(kind, pairs)| (*kind, pairs.iter().map(|p| scene.create_lod_model(&[LodLevel { model: p[0], max_distance: 15.0 }, LodLevel { model: p[1], max_distance: f32::INFINITY }], 3.0).unwrap()).collect()))
        .collect();
    for (kind, models) in &details {
        for m in models {
            scene.set_model_draw_distance(*m, Some(if *kind == DetailKind::Fern { 15.0 } else { 30.0 }));
        }
    }

    // The forest of seed 7, placed as the game places it (the tree's variant and scale, a
    // random wind clip at a random phase; a share of 0.4 of the ferns; details scaled to the
    // game's collision sizes).
    let forest = Forest::generate(7);
    let mut rng = Rng::new(forest.seed ^ 0x7ee5);
    for t in &forest.trees {
        let models = &tree_lods.iter().find(|(k, _)| *k == t.kind).unwrap().1;
        let model = models[t.variant as usize % models.len()];
        let instance = scene.create_instance(model, Mat4::from_scale_rotation_translation(Vec3::splat(t.scale), Quat::from_rotation_y(t.yaw), t.position));
        let clip = if rng.chance(0.5) { "Breeze" } else { "GentleGust" };
        let phase = rng.range(0.0, 24.0);
        if let Some(mut player) = scene.animation(instance) {
            let _ = player.play_named(clip, PlayOptions { start_time: phase, ..PlayOptions::default() });
        }
    }
    for (i, d) in forest.details.iter().enumerate() {
        if d.kind == DetailKind::Fern && (i as f32 * 0.618_034).fract() >= 0.4 {
            continue;
        }
        let models = &details.iter().find(|(k, _)| *k == d.kind).unwrap().1;
        let model = models[d.variant as usize % models.len()];
        let b = scene.model_info(model).unwrap().bounds;
        let extent = (b.max - b.min).max_element().max(0.01);
        let scale = match d.kind {
            DetailKind::Boulder => (2.0 * d.size / extent).clamp(0.4, 2.5),
            DetailKind::Log => (2.0 * d.size / extent).clamp(0.4, 2.0),
            DetailKind::Stump => (2.0 * d.size / extent).clamp(0.5, 2.0),
            DetailKind::Fern => 1.0,
        };
        scene.create_instance(model, Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(d.yaw), d.position));
    }
    // Animals fitted to their sizes (feet on the ground, facing the viewer), and the Avian.
    for (k, (model, length)) in animals.iter().zip([0.4f32, 0.8, 0.9]).enumerate() {
        let b = scene.model_info(*model).unwrap().bounds;
        let scale = length / (b.max.z - b.min.z).max(b.max.x - b.min.x);
        let feet = Vec3::new((b.min.x + b.max.x) * 0.5, b.min.y, (b.min.z + b.max.z) * 0.5);
        let at = Vec3::new(-1.6 + 1.6 * k as f32, 0.0, -4.5);
        let id = scene.create_instance(*model, Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(scale)) * Mat4::from_translation(-feet));
        let _ = scene.animation(id).unwrap().play_named(if k == 1 { "walk" } else { "idle" }, PlayOptions::default());
    }
    let b = scene.model_info(avian).unwrap().bounds;
    let scale = 1.75 / (b.max.y - b.min.y);
    let avian_id = scene.create_instance(avian, Mat4::from_translation(Vec3::new(1.2, 1.9, -6.0)) * Mat4::from_scale(Vec3::splat(scale)) * Mat4::from_translation(-(b.min + b.max) * 0.5));
    let _ = scene.animation(avian_id).unwrap().play_named("fly", PlayOptions::default());

    // The forest's light: the default sun, the forest ambients, fog complete at 35 m, the
    // forest's sky; the forest ground (forest_ground_05, tinted darker and greener, 3 m tiles).
    let env = forest_environment();
    let v = |c: [f32; 3]| Vec3::from_array(c);
    scene.set_lighting(Lighting { sky_ambient: Vec3::new(0.58, 0.64, 0.7), ground_ambient: Vec3::new(0.26, 0.26, 0.2), ..Lighting::default() });
    scene.set_fog(Fog { color: v(env.fog_colour), start: 10.0, end: 35.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: v(env.sky_zenith), horizon: None, sun_disc: true });
    scene.set_quality(QualitySettings { draw_distance: 35.0, animation_distance: 40.0, normal_maps: false, specular: false, ..QualitySettings::default() });
    let ground = GroundMaterial { base_color: Some(texture(&mut scene, &dir, "forest_ground_05_diff", true)), normal: Some(texture(&mut scene, &dir, "forest_ground_05_nor", false)), arm: Some(texture(&mut scene, &dir, "forest_ground_05_arm", false)), tile_size: 3.0, tint: Vec3::new(0.55, 0.68, 0.5) };
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 400.0, height: 0.0, primary: ground, secondary: None, patch_size: 10.0 }).unwrap();
    scene.use_ground(Some(ground));

    scene
}
