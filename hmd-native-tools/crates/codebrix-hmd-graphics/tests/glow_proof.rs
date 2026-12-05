//! GPU proof of glow layers: camera-facing glows (facing each eye), glows
//! fixed in the scene (lying on the ground, standing), a pulse, the near fade, transparent
//! blending, depth testing against models, and the HDR path's bloom on bright glows.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{Fog, GroundMaterial, GroundSettings, Lighting, Scene, SceneOptions, SkyMode, SkySettings};
use codebrix_hmd_graphics::{BloomSettings, Glow, GlowBlend, GlowFacing, GlowLayerOptions, GlowNearFade, GlowPulse};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, proof};

/// A dusk scene: five test figures on a grey ground under a dim sun.
fn dusk_scene(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for k in 0..5 {
        scene.create_instance(model, Mat4::from_translation(Vec3::new(-2.0 + k as f32, 0.0, -3.5 - (k % 2) as f32 * 0.8)));
    }
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.3, -0.25, 0.9), sun_color: Vec3::new(0.25, 0.2, 0.3), sky_ambient: Vec3::new(0.06, 0.07, 0.1), ground_ambient: Vec3::splat(0.03), exposure: 1.0, ambient_up: Vec3::Y });
    scene.set_fog(Fog { color: Vec3::new(0.05, 0.06, 0.09), start: 8.0, end: 40.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.02, 0.03, 0.08), horizon: None, sun_disc: false });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.5, 0.5, 0.48)), secondary: None, patch_size: 2.0 }).unwrap();
    scene.use_ground(Some(ground));
    scene
}

#[test]
fn glow_layers_are_drawn_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = dusk_scene(&proof);
    let viewer = head(Vec3::new(0.0, 1.5, 0.0), 0.0, -0.3);
    proof.measure(&mut scene, "dusk scene, no glows", 1.0, 120, 1.0, |_| viewer);
    let layer = scene.create_glow_layer();
    let mut glows = Vec::new();
    // Fireflies over the figures (camera-facing, pulsing at different phases).
    for i in 0..40 {
        let a = i as f32 * 2.4;
        let p = Vec3::new(a.sin() * 2.6, 0.4 + (i % 7) as f32 * 0.22, -3.8 + a.cos() * 1.4);
        glows.push((Glow::new(p, 0.18, Vec3::new(1.0, 0.85, 0.3), 2.0).with_pulse(GlowPulse { rate: 0.7, depth: 0.8, phase: i as f32 * 0.13 }), GlowFacing::Camera));
    }
    // A blue ring lying on the ground and a standing red sign.
    glows.push((Glow::new(Vec3::new(0.0, 0.02, -3.0), 1.6, Vec3::new(0.2, 0.5, 1.0), 1.5), GlowFacing::flat(Vec3::Y, 1.0)));
    glows.push((Glow::new(Vec3::new(1.8, 1.0, -5.5), 0.9, Vec3::new(1.0, 0.15, 0.1), 2.5), GlowFacing::flat(Vec3::Z, 2.0)));
    // A big glow right in front of the eyes: the near fade must hide it.
    glows.push((Glow::new(Vec3::new(0.0, 1.45, -0.3), 0.5, Vec3::new(1.0, 1.0, 1.0), 4.0), GlowFacing::Camera));
    assert!(scene.set_glows(layer, &glows));
    scene.set_glow_layer_options(layer, GlowLayerOptions { near_fade: Some(GlowNearFade::default()), ..GlowLayerOptions::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "glow-1-fireflies-ring-sign-near-fade");
    proof.capture(&mut scene, 1.7, &viewer, 0.7, "glow-2-pulse-later");
    proof.measure(&mut scene, "same + 43 glows (additive, near fade)", 1.0, 120, 1.0, |_| viewer);
    scene.set_glow_layer_options(layer, GlowLayerOptions { blend: GlowBlend::Transparent, near_fade: Some(GlowNearFade::default()), visible: true });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "glow-3-transparent");
    scene.set_glow_layer_options(layer, GlowLayerOptions { near_fade: Some(GlowNearFade::default()), ..GlowLayerOptions::default() });
    scene.set_bloom(Some(BloomSettings { threshold: 1.0, ..BloomSettings::default() }));
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "glow-4-bloom");
    scene.set_bloom(None);
    scene.set_glow_layer_options(layer, GlowLayerOptions { visible: false, ..GlowLayerOptions::default() });
    proof.capture(&mut scene, 1.0, &viewer, 0.7, "glow-5-hidden");
    assert!(scene.destroy_glow_layer(layer));
    assert!(!scene.set_glows(layer, &glows));
}
