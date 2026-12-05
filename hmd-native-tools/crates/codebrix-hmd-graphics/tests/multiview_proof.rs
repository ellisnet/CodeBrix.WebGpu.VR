//! GPU proof of single-pass stereo (multiview): the one-pass frame draws
//! the same pictures as two passes (every renderer: models, meshes, ground, sky, skybox, mask,
//! glows, particles, fade, the HDR path with bloom), and the cost with and without it, per
//! renderer, in the game's forest and in a temple - GPU time of both eyes and the CPU time of
//! preparing and recording the frame.
//!
//! The forest and temple scenes need the CBMD blobs made outside the repository
//! (`CODEBRIX_HMD_MODEL_BLOBS`, see forest_models_proof.rs; the temple is `temple-T05.cbmd`, the
//! game's "Violet Lotus of the Rain" at its 1024-texel temple setting); without them those parts
//! print SKIPPED.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{BloomSettings, Color4, EmitterShape, FadeSettings, Fog, Glow, GlowFacing, GroundMaterial, GroundSettings, Lighting, LitAlphaMode, LitMaterial, MeshShapes, MultiviewMode, ParticleEmitter, ParticleSystemOptions, PlayOptions, ProceduralSkyOptions, QualitySettings, Scene, SceneOptions, SkyMode, SkySettings, Skybox};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::placeholder::build_placeholder_forest;
use support::{head, proof};

/// Every renderer at once: five animated figures (skinned, node-animated, alpha-tested), lit
/// meshes (one blended), the ground, the sky, glows, particles.
fn everything(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    proof.set_masks(&mut scene);
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5 {
        let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
        if let Some(mut player) = scene.animation(id) {
            let _ = player.play(0, PlayOptions { start_time: k as f32 * 0.3, ..PlayOptions::default() });
        }
    }
    let cube = scene.create_mesh(&MeshShapes::cube(0.4, None)).unwrap();
    let red = scene.create_material(&LitMaterial::new(Color4::new(0.8, 0.15, 0.1, 1.0))).unwrap();
    let glass = scene.create_material(&LitMaterial { alpha_mode: LitAlphaMode::Blend, ..LitMaterial::new(Color4::new(0.2, 0.5, 0.9, 0.5)) }).unwrap();
    scene.create_mesh_instance(cube, red, Mat4::from_translation(Vec3::new(-1.2, 0.2, -2.4)));
    scene.create_mesh_instance(cube, glass, Mat4::from_translation(Vec3::new(1.0, 0.8, -2.6)));
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.4, -0.6, -0.5), ..Lighting::default() });
    scene.set_fog(Fog { color: Vec3::new(0.6, 0.66, 0.72), start: 10.0, end: 60.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.25, 0.4, 0.7), horizon: None, sun_disc: true });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.4, 0.42, 0.3)), secondary: Some(GroundMaterial::color(Vec3::new(0.5, 0.45, 0.35))), patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    let layer = scene.create_glow_layer();
    let glows: Vec<(Glow, GlowFacing)> = (0..30).map(|i| (Glow::new(Vec3::new((i as f32 * 0.7).sin() * 2.5, 0.5 + (i % 5) as f32 * 0.25, -3.6 + (i as f32 * 0.7).cos()), 0.15, Vec3::new(1.0, 0.8, 0.3), 2.0), GlowFacing::Camera)).collect();
    scene.set_glows(layer, &glows);
    let sparks = scene.create_particle_system(&ParticleSystemOptions { capacity: 1024, seed: 4, ..ParticleSystemOptions::default() }).unwrap();
    scene.set_particle_emitter(sparks, 0, ParticleEmitter { shape: EmitterShape::Sphere { radius: 0.1 }, position: Vec3::new(0.0, 1.0, -3.0), spread: std::f32::consts::PI, rate: 300.0, ..ParticleEmitter::default() });
    scene
}

/// Mean and largest per-channel difference of two captures (8-bit).
fn difference(a: &[u8], b: &[u8]) -> (f64, u8) {
    let mut sum = 0u64;
    let mut max = 0u8;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        sum += u64::from(d);
        max = max.max(d);
    }
    (sum as f64 / a.len() as f64, max)
}

#[test]
fn one_pass_draws_the_same_pictures_as_two_passes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = everything(&proof);
    eprintln!("multiview supported by {}: {} (max views {})", proof.gpu.adapter_name(), scene.multiview_supported(), proof.gpu.limits().max_multiview_view_count);
    if !scene.multiview_supported() {
        eprintln!("SKIPPED: the adapter offers no multiview");
        return;
    }
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.25);
    // Warm up the particles to the same state for both pictures: the same frames, then the same
    // time for both captures (a capture at the same scene time steps nothing).
    for i in 0..60 {
        proof.frame(&mut scene, i as f64 / 90.0, &viewer, 0.25);
    }
    let t = 59.0 / 90.0;
    let cases: [(&str, Box<dyn Fn(&mut Scene)>); 3] = [
        ("everything", Box::new(|_: &mut Scene| {})),
        ("hdr-bloom-fade", Box::new(|s: &mut Scene| {
            s.set_bloom(Some(BloomSettings { threshold: 1.0, ..BloomSettings::default() }));
            s.set_fade(FadeSettings { color: Vec3::new(0.1, 0.0, 0.2), amount: 0.3 });
        })),
        ("skybox", Box::new(|s: &mut Scene| {
            s.set_bloom(None);
            s.set_fade(FadeSettings { color: Vec3::ZERO, amount: 0.0 });
            let sky = s.create_procedural_sky(&ProceduralSkyOptions::default(), None);
            s.set_skybox(Some(Skybox { environment: sky, blur: 0.0, intensity: 1.0, rotation: 0.0 }));
        })),
    ];
    for (name, setup) in cases {
        setup(&mut scene);
        scene.set_multiview(MultiviewMode::Off);
        proof.capture(&mut scene, t, &viewer, 0.7, &format!("multiview-{name}-0-two-passes"));
        let two = proof.last_capture.clone();
        assert!(!scene.multiview_frame());
        scene.set_multiview(MultiviewMode::On);
        proof.capture(&mut scene, t, &viewer, 0.7, &format!("multiview-{name}-1-one-pass"));
        let one = proof.last_capture.clone();
        assert!(scene.multiview_frame(), "the frame was drawn in one pass");
        let (mean, max) = difference(&two, &one);
        eprintln!("{name}: one pass vs two passes: mean difference {mean:.4}, largest {max} of 255");
        assert!(mean < 0.05 && max <= 2, "{name}: the one-pass picture differs (mean {mean}, largest {max})");
    }
}

/// Measures `scene` with two passes (into two textures, and into the layers of one) and with
/// one pass, recording the three lines.
fn both_ways(proof: &mut support::Proof, scene: &mut Scene, name: &str, start: f64, scale: f32, at: support::Pose) {
    scene.set_multiview(MultiviewMode::Off);
    proof.measure(scene, &format!("{name} - TWO passes (two eye textures)"), start, 180, scale, |_| at);
    proof.eye_layers = true;
    proof.measure(scene, &format!("{name} - TWO passes (layers of one eye texture, as the display's)"), start, 180, scale, |_| at);
    proof.eye_layers = false;
    scene.set_multiview(MultiviewMode::On);
    proof.measure(scene, &format!("{name} - ONE pass (multiview)"), start, 180, scale, |_| at);
    scene.set_multiview(MultiviewMode::Off);
}

#[test]
fn multiview_cost_per_renderer() {
    let Some(mut proof) = proof() else { return };
    {
        let probe = Scene::new(&proof.gpu, SceneOptions::default());
        if !probe.multiview_supported() {
            eprintln!("SKIPPED: the adapter offers no multiview");
            return;
        }
    }
    let ahead = head(Vec3::new(0.0, 1.6, 0.0), 0.0, 0.0);
    // The sky alone (the fixed pipelines: mask, sky).
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    proof.set_masks(&mut scene);
    both_ways(&mut proof, &mut scene, "multiview: sky + mask only", 0.0, 1.0, ahead);
    scene.set_multiview(MultiviewMode::Auto);
    proof.frame(&mut scene, 0.0, &ahead, 0.25);
    proof.frame(&mut scene, 0.0, &ahead, 0.25);
    assert!(!scene.multiview_frame(), "Auto keeps a light frame in two passes");
    // Meshes: the placeholder forest (2546 boxes).
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    build_placeholder_forest(&mut scene, 7);
    both_ways(&mut proof, &mut scene, "multiview: placeholder forest (meshes, ground, sky)", 0.0, 1.0, ahead);
    // Every small renderer: figures, meshes, glows, particles.
    let mut scene = everything(&proof);
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.25);
    both_ways(&mut proof, &mut scene, "multiview: 5 figures + meshes + 30 glows + particles", 1.0, 1.0, viewer);
    scene.set_bloom(Some(BloomSettings::default()));
    both_ways(&mut proof, &mut scene, "multiview: same on the HDR path with bloom", 1.0, 1.0, viewer);

    let Some(dir) = support::forest_models::blob_dir() else { return };
    // The game's forest (seed 7, from the start), at render scale 1.0 and 0.75.
    let mut scene = support::forest_models::forest_scene(&proof, &dir);
    both_ways(&mut proof, &mut scene, "multiview: forest with the game's models (seed 7, start)", 5.0, 1.0, ahead);
    both_ways(&mut proof, &mut scene, "multiview: forest with the game's models (seed 7, start), scale 0.75", 5.0, 0.75, ahead);
    scene.set_multiview(MultiviewMode::Auto);
    proof.frame(&mut scene, 5.0, &ahead, 0.25);
    proof.frame(&mut scene, 5.0, &ahead, 0.25);
    assert!(scene.multiview_frame(), "Auto draws the forest in one pass");
    proof.measure(&mut scene, "multiview: forest with the game's models (seed 7, start) - AUTO", 5.0, 180, 1.0, |_| ahead);
    scene.set_bloom(Some(BloomSettings::default()));
    proof.frame(&mut scene, 5.0, &ahead, 0.25);
    assert!(!scene.multiview_frame(), "Auto keeps the HDR path in two passes");
    scene.set_bloom(None);
    scene.set_multiview(MultiviewMode::Off);
    drop(scene);
    // A temple: the game's T05 (400 856 triangles, 1024-texel textures), from the arrival point.
    let temple = dir.join("temple-T05.cbmd");
    if !temple.exists() {
        eprintln!("SKIPPED: no temple-T05.cbmd in the blob folder");
        return;
    }
    let mut scene = Scene::new(&proof.gpu, SceneOptions { max_anisotropy: 2, ..SceneOptions::default() });
    proof.set_masks(&mut scene);
    let models = support::forest_models::load(&mut scene, &dir, "temple-T05");
    assert!(scene.wait_for_loads(Duration::from_secs(120)));
    scene.create_instance(models[0], Mat4::IDENTITY);
    scene.set_lighting(Lighting { sky_ambient: Vec3::new(0.55, 0.55, 0.65), ground_ambient: Vec3::new(0.3, 0.28, 0.25), ..Lighting::default() });
    scene.set_fog(Fog { color: Vec3::new(0.66, 0.6, 0.6), start: 30.0, end: 160.0, max_amount: 0.7 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.18, 0.2, 0.42), horizon: Some(Vec3::new(0.95, 0.75, 0.62)), sun_disc: true });
    scene.set_quality(QualitySettings { normal_maps: false, specular: false, ..QualitySettings::default() });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.42, 0.45, 0.32)), secondary: Some(GroundMaterial::color(Vec3::new(0.5, 0.48, 0.4))), patch_size: 4.0 }).unwrap();
    scene.use_ground(Some(ground));
    let arrival = head(Vec3::new(0.0, 1.6, 34.0), 0.0, 0.05);
    proof.capture(&mut scene, 1.0, &arrival, 0.7, "multiview-temple-T05-arrival");
    both_ways(&mut proof, &mut scene, "multiview: temple T05 (game model, from the arrival point)", 1.0, 1.0, arrival);
    let inside = head(Vec3::new(0.0, 1.6, 8.0), 0.0, 0.1);
    both_ways(&mut proof, &mut scene, "multiview: temple T05 (inside, looking at the centre)", 1.0, 1.0, inside);
}
