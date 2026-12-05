//! GPU proof of particle systems: the compute step once per frame driven
//! by the scene time, several emitter shapes, a moving emitter, bursts, gravity and drag,
//! velocity-stretched sparks, a textured shape, lit transparent smoke, the HDR path's bloom on
//! bright particles, and the cost of all of it for two eyes.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{BloomSettings, EmitterShape, GlowBlend, ParticleEmitter, ParticleSettings, ParticleStretch, ParticleSystemOptions, TextureOptions};
use codebrix_hmd_graphics::{Fog, GroundMaterial, GroundSettings, Lighting, Scene, SceneOptions, SkyMode, SkySettings};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, proof};

/// A dusk scene: five test figures on a grey ground under a dim sun (the glow proof's).
fn dusk_scene(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5 {
        scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
    }
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.3, -0.25, 0.9), sun_color: Vec3::new(0.5, 0.42, 0.5), sky_ambient: Vec3::new(0.1, 0.11, 0.16), ground_ambient: Vec3::splat(0.05), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.05, 0.06, 0.09), start: 8.0, end: 40.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.02, 0.03, 0.08), horizon: None, sun_disc: false });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.5, 0.5, 0.48)), secondary: None, patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    scene
}

/// A 32 x 32 white four-pointed star with soft edges (straight alpha), the snow's shape.
fn star() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let (u, v) = ((x as f32 + 0.5) / 16.0 - 1.0, (y as f32 + 0.5) / 16.0 - 1.0);
            let arms = (1.0 - (u.abs() * v.abs()).sqrt() * 6.0).max(0.0) * (1.0 - (u * u + v * v).sqrt()).max(0.0);
            pixels.extend_from_slice(&[255, 255, 255, (arms.min(1.0) * 255.0) as u8]);
        }
    }
    pixels
}

#[test]
fn particle_systems_are_simulated_once_and_drawn_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = dusk_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.2);
    proof.measure(&mut scene, "dusk scene, no particles", 1.0, 120, 1.0, |_| viewer);

    // A fire: a cone of warm sprites rising and shrinking, additive.
    let fire = scene.create_particle_system(&ParticleSystemOptions { capacity: 2048, seed: 3, ..ParticleSystemOptions::default() }).unwrap();
    scene.set_particle_emitter(fire, 0, ParticleEmitter { shape: EmitterShape::Cone { radius: 0.25, angle: 0.25 }, position: Vec3::new(-1.2, 0.05, -3.0), direction: Vec3::Y, rate: 600.0, speed_min: 0.6, speed_max: 1.4, lifetime_min: 0.6, lifetime_max: 1.4, ..ParticleEmitter::default() });
    scene.set_particle_settings(fire, ParticleSettings { acceleration: Vec3::new(0.0, 0.6, 0.0), drag: 0.8, size_at_birth: 0.22, size_at_death: 0.04, color_at_birth: Vec3::new(1.0, 0.75, 0.3), color_at_death: Vec3::new(0.9, 0.15, 0.02), intensity: 1.6, ..ParticleSettings::default() });
    // Sparks: bursts in every direction under gravity, stretched along their motion; a second
    // emitter of the same system sweeps a circle (a moving emitter's trail).
    let sparks = scene.create_particle_system(&ParticleSystemOptions { capacity: 2048, seed: 9, ..ParticleSystemOptions::default() }).unwrap();
    scene.set_particle_emitter(sparks, 0, ParticleEmitter { position: Vec3::new(1.2, 1.2, -3.2), spread: std::f32::consts::PI, rate: 40.0, speed_min: 1.5, speed_max: 3.5, lifetime_min: 0.8, lifetime_max: 1.6, ..ParticleEmitter::default() });
    let sweeper = scene.add_particle_emitter(sparks, ParticleEmitter { position: Vec3::new(0.0, 1.0, -4.0), spread: 0.2, rate: 400.0, speed_min: 0.05, speed_max: 0.1, lifetime_min: 0.8, lifetime_max: 0.8, ..ParticleEmitter::default() }).unwrap();
    scene.set_particle_settings(sparks, ParticleSettings { acceleration: Vec3::new(0.0, -4.0, 0.0), size_at_birth: 0.05, size_at_death: 0.03, color_at_birth: Vec3::new(1.0, 0.95, 0.6), color_at_death: Vec3::new(1.0, 0.4, 0.1), intensity: 2.5, fade_out: 0.4, ..ParticleSettings::default() });
    scene.set_particle_stretch(sparks, Some(ParticleStretch { factor: 0.06, max: 6.0 }));
    // Lit smoke: transparent grey puffs lit by the dim sun and the ambient.
    let smoke = scene.create_particle_system(&ParticleSystemOptions { capacity: 512, seed: 5, blend: GlowBlend::Transparent, ..ParticleSystemOptions::default() }).unwrap();
    scene.set_particle_emitter(smoke, 0, ParticleEmitter { shape: EmitterShape::Sphere { radius: 0.2 }, position: Vec3::new(0.3, 0.3, -5.5), direction: Vec3::new(0.2, 1.0, 0.0), spread: 0.5, rate: 60.0, speed_min: 0.3, speed_max: 0.6, lifetime_min: 2.5, lifetime_max: 3.5, ..ParticleEmitter::default() });
    scene.set_particle_settings(smoke, ParticleSettings { size_at_birth: 0.3, size_at_death: 1.1, color_at_birth: Vec3::splat(0.9), color_at_death: Vec3::splat(0.6), opacity_at_birth: 0.5, opacity_at_death: 0.2, fade_out: 0.5, ..ParticleSettings::default() });
    scene.set_particles_lit(smoke, true);
    // Snow: a box above the scene, slow and drifting, textured stars.
    let snow = scene.create_particle_system(&ParticleSystemOptions { capacity: 1024, seed: 11, ..ParticleSystemOptions::default() }).unwrap();
    let star_texture = scene.create_texture(32, 32, &star(), &TextureOptions::default()).unwrap();
    scene.set_particle_emitter(snow, 0, ParticleEmitter { shape: EmitterShape::Box { half_extents: Vec3::new(3.0, 0.1, 2.5) }, position: Vec3::new(0.0, 2.6, -4.0), direction: -Vec3::Y, spread: 0.3, rate: 150.0, speed_min: 0.3, speed_max: 0.5, lifetime_min: 5.0, lifetime_max: 6.0, ..ParticleEmitter::default() });
    scene.set_particle_settings(snow, ParticleSettings { size_at_birth: 0.08, size_at_death: 0.08, color_at_birth: Vec3::new(0.8, 0.9, 1.0), color_at_death: Vec3::new(0.8, 0.9, 1.0), fade_out: 0.2, ..ParticleSettings::default() });
    assert!(scene.set_particle_texture(snow, Some(star_texture)).unwrap());

    // Run 3 s of frames at 90 Hz, the sweeping emitter going round a circle, a burst of sparks at
    // 2.5 s.
    let mut t = 0.0f64;
    while t < 3.0 {
        let a = (t * 3.0) as f32;
        let mut e = scene.particle_emitter(sparks, sweeper).unwrap();
        e.position = Vec3::new(a.cos() * 0.8, 1.0, -4.0 + a.sin() * 0.5);
        scene.set_particle_emitter(sparks, sweeper, e);
        if (t - 2.5).abs() < 0.5 / 90.0 {
            scene.burst_particles(sparks, 0, 400);
        }
        proof.frame(&mut scene, t, &viewer, 0.25);
        t += 1.0 / 90.0;
    }
    let info = scene.particle_system_info(fire).unwrap();
    eprintln!("fire after 3 s: {info:?}");
    assert!(info.spawned > 1500 && info.alive_at_most > 0 && (info.simulated_time - 3.0).abs() < 0.02, "{info:?}");
    assert_eq!(scene.particle_system_info(sparks).unwrap().emitters, 2);
    proof.capture(&mut scene, t, &viewer, 0.7, "particles-1-fire-sparks-smoke-snow");
    // Paused clock (the same scene time again): nothing moves, nothing is spawned.
    let before = scene.particle_system_info(fire).unwrap();
    proof.frame(&mut scene, t, &viewer, 0.25);
    assert_eq!(scene.particle_system_info(fire).unwrap().spawned, before.spawned, "a frame of the same time steps nothing");
    // Close up, beside the fire: the sprites face each eye.
    let near = head(Vec3::new(-1.0, 0.9, -1.9), 0.25, -0.3);
    proof.capture(&mut scene, t + 1.0 / 90.0, &near, 0.7, "particles-2-close-to-the-fire");
    // Bloom on the HDR path.
    scene.set_bloom(Some(BloomSettings { threshold: 1.0, ..BloomSettings::default() }));
    proof.capture(&mut scene, t + 2.0 / 90.0, &viewer, 0.7, "particles-3-bloom");
    scene.set_bloom(None);
    proof.measure(&mut scene, "same + 4 particle systems (5632 slots: fire, stretched sparks 2 emitters, lit smoke, textured snow)", t + 3.0 / 90.0, 120, 1.0, |_| viewer);
    // A reset empties a system; hiding one stops drawing it.
    assert!(scene.reset_particle_system(fire));
    assert!(scene.set_particle_system_visible(snow, false));
    // The next frame comes 1.4 s after the last measured one: one step of the longest step (0.1 s).
    proof.capture(&mut scene, t + 3.0, &viewer, 0.7, "particles-4-fire-reset-snow-hidden");
    assert_eq!(scene.particle_system_info(fire).unwrap().spawned, 60, "one 0.1 s step of fire after the reset");
    assert!(scene.destroy_particle_system(smoke));
    assert!(scene.particle_system_info(smoke).is_none());
    assert!(scene.create_particle_system(&ParticleSystemOptions { capacity: 0, ..ParticleSystemOptions::default() }).is_err());
}
