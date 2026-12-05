//! GPU proofs of environments: environments baked from a panorama and from the analytic
//! sky, image-based light on models and the ground, the environment as a skybox (sharp and
//! blurred), the tone operators, the HDR path and bloom - both eyes, with their costs.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{BloomSettings, Color4, EnvironmentOptions, FloatImage, Fog, GroundMaterial, GroundSettings, ImageLighting, Lighting, PlayOptions, ProceduralSkyOptions, Scene, SceneOptions, Skybox, ToneMapOperator};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, proof};

/// Five figures, the middle three with metallic heads of rising roughness, on a ground; a sun.
fn figures_scene(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let mut models = vec![figure()];
    for roughness in [0.05f32, 0.3, 0.6] {
        let mut shiny = figure();
        let head = &mut shiny.materials[1];
        head.metallic_factor = 1.0;
        head.roughness_factor = roughness;
        head.base_color_factor = codebrix_hmd_graphics::glam::Vec4::new(0.95, 0.93, 0.88, 1.0);
        models.push(shiny);
    }
    let refs: Vec<_> = models.iter().collect();
    let blob: Arc<[u8]> = write_models(&refs).into();
    let ids = scene.load_model(blob, None).unwrap();
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5usize {
        let model = ids[[0, 1, 2, 3, 0][k]];
        let id = scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
        scene.animation(id).unwrap().play_named("sway", PlayOptions { start_time: k as f32 * 0.3, ..PlayOptions::default() }).unwrap();
    }
    scene.set_lighting(Lighting { sun_direction: Vec3::new(-0.4, -1.0, -0.5).normalize(), sun_color: Vec3::new(2.2, 2.1, 1.9), sky_ambient: Vec3::new(0.3, 0.36, 0.48), ground_ambient: Vec3::splat(0.15), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.56, 0.64, 0.74), start: 30.0, end: 150.0, max_amount: 1.0 });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.5, 0.48, 0.42)), secondary: Some(GroundMaterial::color(Vec3::new(0.42, 0.45, 0.38))), patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    scene
}

/// A synthetic HDR panorama (equirectangular 1024 x 512): a blue-to-white sky with a sun of
/// radiance 200, a warm horizon band with darker "mountains", a brown ground, and a red and a
/// green panel on opposite sides (to see the reflections turn).
fn panorama() -> FloatImage {
    let (w, h) = (1024u32, 512u32);
    let mut pixels = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let elevation = (0.5 - v) * std::f32::consts::PI;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let azimuth = (u - 0.5) * std::f32::consts::TAU;
            let d = Vec3::new(elevation.cos() * azimuth.sin(), elevation.sin(), -elevation.cos() * azimuth.cos());
            let mountains = 0.06 + 0.05 * (azimuth * 5.0).sin() * (azimuth * 3.0).cos();
            let mut c = if elevation > mountains {
                let t = (elevation / 1.57).clamp(0.0, 1.0).sqrt();
                Vec3::new(0.9, 0.85, 0.8).lerp(Vec3::new(0.15, 0.3, 0.7), t)
            } else if elevation > 0.0 {
                Vec3::new(0.18, 0.2, 0.16)
            } else {
                Vec3::new(0.25, 0.18, 0.12)
            };
            if (azimuth - 1.57).abs() < 0.25 && elevation.abs() < 0.3 {
                c = Vec3::new(1.5, 0.1, 0.08);
            }
            if (azimuth + 1.57).abs() < 0.25 && elevation.abs() < 0.3 {
                c = Vec3::new(0.1, 1.2, 0.15);
            }
            let sun = Vec3::new(0.4, 1.0, 0.5).normalize();
            if d.dot(sun) > 0.9995 {
                c = Vec3::splat(200.0);
            }
            pixels.extend_from_slice(&c.to_array());
        }
    }
    FloatImage::new(w, h, pixels).unwrap()
}

#[test]
fn environments_light_models_and_show_as_skyboxes_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = figures_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.25);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "environment-0-gradient-sky-ambient-colours");
    proof.measure(&mut scene, "figures (3 metallic heads), gradient sky, ambient colours", 1.0, 120, 1.0, |_| viewer);

    let sky = scene.create_procedural_sky(&ProceduralSkyOptions::default(), None);
    let info = scene.environment_info(sky).unwrap();
    assert_eq!((info.size, info.irradiance_size, info.prefiltered_size, info.prefiltered_mip_levels, info.is_procedural), (512, 32, 256, 6, true));
    assert!(scene.set_image_lighting(Some(ImageLighting::new(sky))));
    assert!(scene.set_skybox(Some(Skybox::new(sky))));
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "environment-1-procedural-sky-light-and-skybox");
    proof.measure(&mut scene, "same, procedural sky environment: image light + skybox", 1.0, 120, 1.0, |_| viewer);

    let started = std::time::Instant::now();
    let hdr = scene.create_environment(&panorama(), Some(&EnvironmentOptions::default()));
    proof.gpu.wait_idle().unwrap();
    eprintln!("COST-NOTE baking a 1024 x 512 panorama (512 cube, 32 irradiance, 256 x 6 prefiltered, 128 samples): {:.1} ms wall", started.elapsed().as_secs_f64() * 1000.0);
    assert!(scene.set_image_lighting(Some(ImageLighting { environment: hdr, intensity: 1.0, rotation: 0.0 })));
    assert!(scene.set_skybox(Some(Skybox::new(hdr))));
    let around = head(Vec3::new(0.0, 1.5, 0.0), 0.9, -0.15);
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "environment-2-panorama-light-and-skybox");
    proof.capture(&mut scene, 1.0, &around, 0.7, "environment-3-panorama-looking-left");
    scene.set_skybox(Some(Skybox { blur: 0.6, ..Skybox::new(hdr) }));
    scene.set_image_lighting(Some(ImageLighting { environment: hdr, intensity: 1.0, rotation: 1.2 }));
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "environment-4-blurred-skybox-turned-light");
    proof.measure(&mut scene, "same, panorama environment, blurred skybox", 1.0, 120, 1.0, |_| viewer);
    assert!(scene.destroy_environment(hdr));
    assert!(scene.skybox().is_none() && scene.image_lighting().is_none());
    assert!(!scene.set_skybox(Some(Skybox::new(hdr))));
}

#[test]
fn tone_operators_the_hdr_path_and_bloom() {
    let Some(mut proof) = proof() else { return };
    let mut scene = figures_scene(&proof);
    let sky = scene.create_procedural_sky(&ProceduralSkyOptions { sun_intensity: 3.0, sun_angular_radius: 0.03, ..ProceduralSkyOptions::default() }, None);
    scene.set_image_lighting(Some(ImageLighting::new(sky)));
    scene.set_skybox(Some(Skybox::new(sky)));
    // Looking up towards the sun (its disc is about 1000 times white).
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.65, 0.25);
    for (operator, name) in [(ToneMapOperator::Filmic, "filmic"), (ToneMapOperator::AcesFitted, "aces-fitted"), (ToneMapOperator::KhronosPbrNeutral, "khronos-neutral"), (ToneMapOperator::Reinhard, "reinhard"), (ToneMapOperator::None, "clamp")] {
        scene.set_tone_mapping(operator);
        proof.capture(&mut scene, 1.0, &viewer, 0.5, &format!("tone-{name}"));
    }
    scene.set_tone_mapping(ToneMapOperator::Filmic);
    // The same frame with the curve in the shaders and on the HDR path (captured back to back:
    // they must match but for rounding and edge resolves).
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "tone-hdr-0-filmic-in-shader");
    scene.set_hdr(true);
    assert!(scene.is_hdr());
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "tone-hdr-1-filmic-hdr-path");
    scene.set_hdr(false);
    proof.measure(&mut scene, "sunny figures with environment, tone curve in the shaders", 1.0, 120, 1.0, |_| viewer);
    scene.set_hdr(true);
    proof.measure(&mut scene, "same on the HDR path (half-float target + tone pass)", 1.0, 120, 1.0, |_| viewer);
    // Bloom: a softer sun light, the view up at the sky's sun disc (about 300 times white).
    scene.set_lighting(Lighting { sun_direction: Vec3::new(-0.4, -1.0, -0.5).normalize(), sun_color: Vec3::new(1.0, 0.95, 0.86), sky_ambient: Vec3::new(0.3, 0.36, 0.48), ground_ambient: Vec3::splat(0.15), exposure: 0.8, ambient_up: Vec3::Y });
    let towards_sun = head(Vec3::new(0.0, 1.5, 0.0), -2.47, 0.8);
    proof.capture(&mut scene, 1.0, &towards_sun, 0.7, "tone-hdr-2-towards-the-sun-no-bloom");
    scene.set_bloom(Some(BloomSettings::default()));
    proof.capture(&mut scene, 1.0, &towards_sun, 0.7, "tone-hdr-3-towards-the-sun-bloom");
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "tone-hdr-4-figures-bloom");
    proof.measure(&mut scene, "same + bloom (threshold 1.5, 6 levels)", 1.0, 120, 1.0, |_| viewer);
    scene.set_bloom(Some(BloomSettings { radius: 4, ..BloomSettings::default() }));
    proof.measure(&mut scene, "same + bloom (4 levels)", 1.0, 120, 1.0, |_| viewer);
    scene.set_hdr(false);
    scene.set_bloom(None);
    assert!(!scene.is_hdr());
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "tone-hdr-5-back-to-the-shader-curve");
    let _ = Color4::WHITE;
}
