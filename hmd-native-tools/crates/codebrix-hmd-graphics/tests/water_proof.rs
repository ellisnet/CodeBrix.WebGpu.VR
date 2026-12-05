//! GPU proof of water: a wave field stepped by the scene time and
//! disturbed by drops, open-water waves and detail ripples on a water surface, drawn in both
//! eyes each from its OWN capture of the scene behind it (refraction, depth tint, caustics,
//! screen-space and environment reflections, sun glints, the sun's cascaded shadow, a soft
//! shore), a surface shaped by a coverage mask, and the costs - the scene without water, with one
//! surface (two captures a frame), with shadows.

mod support;

use std::sync::Arc;
use std::time::Duration;

use codebrix_hmd_graphics::glam::{Mat4, Vec2, Vec3};
use codebrix_hmd_graphics::{Color4, Fog, GroundMaterial, GroundSettings, ImageLighting, Lighting, LitMaterial, MeshShapes, OpenWaterWaves, ProceduralSkyOptions, Scene, SceneOptions, ShadowSettings, SkyMode, SkySettings, Skybox, WaterCoverage, WaterField, WaterLook, WaterMask, WaterSurface, WaveDrop, WaveFieldOptions};
use support::cbmd_writer::write_models;
use support::figure::figure;
use support::{head, proof};

/// A sunny pond scene: sand ground, three figures and a red cube standing in the water, a white
/// pillar rising out of it, a dark post on the shore, a procedural sky as skybox and image light.
fn pond(proof: &support::Proof) -> Scene {
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    proof.set_masks(&mut scene);
    let blob: Arc<[u8]> = write_models(&[&figure()]).into();
    let model = scene.load_model(blob, None).unwrap()[0];
    assert!(scene.wait_for_loads(Duration::from_secs(30)));
    for (k, x) in [-1.6f32, 0.2, 1.8].iter().enumerate() {
        scene.create_instance(model, Mat4::from_translation(Vec3::new(*x, 0.0, -5.0 - k as f32 * 0.7)));
    }
    let cube = scene.create_mesh(&MeshShapes::cube(1.0, None)).unwrap();
    let red = scene.create_material(&LitMaterial::new(Color4::new(0.75, 0.12, 0.08, 1.0))).unwrap();
    let white = scene.create_material(&LitMaterial::new(Color4::new(0.9, 0.9, 0.85, 1.0))).unwrap();
    let dark = scene.create_material(&LitMaterial::new(Color4::new(0.2, 0.15, 0.1, 1.0))).unwrap();
    scene.create_mesh_instance(cube, red, Mat4::from_scale_rotation_translation(Vec3::new(0.8, 0.8, 0.8), Default::default(), Vec3::new(-0.6, 0.25, -3.6)));
    scene.create_mesh_instance(cube, white, Mat4::from_scale_rotation_translation(Vec3::new(0.35, 2.6, 0.35), Default::default(), Vec3::new(1.0, 1.3, -6.5)));
    scene.create_mesh_instance(cube, dark, Mat4::from_scale_rotation_translation(Vec3::new(0.25, 1.4, 0.25), Default::default(), Vec3::new(-3.4, 0.7, -2.2)));
    scene.set_lighting(Lighting { sun_direction: Vec3::new(0.35, -0.55, 0.75), ..Lighting::default() });
    scene.set_fog(Fog { color: Vec3::new(0.62, 0.7, 0.78), start: 20.0, end: 120.0, max_amount: 1.0 });
    scene.set_sky(SkySettings { mode: SkyMode::Gradient, zenith: Vec3::new(0.25, 0.42, 0.75), horizon: None, sun_disc: true });
    let ground = scene.create_ground(&GroundSettings { center: Vec2::ZERO, size: 0.0, height: 0.0, primary: GroundMaterial::color(Vec3::new(0.62, 0.55, 0.4)), secondary: Some(GroundMaterial::color(Vec3::new(0.5, 0.46, 0.34))), patch_size: 1.5 }).unwrap();
    scene.use_ground(Some(ground));
    let sky = scene.create_procedural_sky(&ProceduralSkyOptions::default(), None);
    scene.set_skybox(Some(Skybox { environment: sky, blur: 0.0, intensity: 1.0, rotation: 0.0 }));
    scene.set_image_lighting(Some(ImageLighting { environment: sky, intensity: 1.0, rotation: 0.0 }));
    scene
}

#[test]
fn water_is_drawn_in_both_eyes_from_each_eyes_own_capture() {
    let Some(mut proof) = proof() else { return };
    let mut scene = pond(&proof);
    assert!(scene.water_refusal().is_none());
    let viewer = head(Vec3::new(0.0, 1.7, 0.0), 0.0, -0.32);
    proof.measure(&mut scene, "pond scene without water (3 figures, 3 meshes, ground, skybox, image light)", 0.0, 120, 1.0, |_| viewer);

    // A wave field under the pond, drops pressed into it; open-water swell and the default
    // ripples; the default look (caustics, screen reflections, glints).
    let field = scene.create_wave_field(&WaveFieldOptions { columns: 256, rows: 192, size: Vec2::new(8.0, 6.0), wave_speed: 1.2, ..WaveFieldOptions::default() }).unwrap();
    let surface = WaterSurface {
        center: Vec3::new(0.0, 0.55, -4.8),
        size: Vec2::new(8.0, 6.0),
        grid: 160,
        field: Some(WaterField::of(field, Vec2::new(8.0, 6.0))),
        open_waves: Some(OpenWaterWaves::from_wind(0.4, 2.5, 6, 3)),
        ..WaterSurface::default()
    };
    let pond_id = scene.create_water_surface(&surface);
    let mut t = 0.0f64;
    let mut drops = 0;
    while t < 2.0 {
        if (t * 90.0) as i32 % 30 == 0 {
            let at = Vec3::new(((drops as f32) * 2.3).sin() * 2.5, 0.55, -4.8 + ((drops as f32) * 1.7).cos() * 1.8);
            scene.wave_field_drop(field, WaveDrop { position: surface.to_field(at), radius: 0.12, depth: 0.05 });
            drops += 1;
        }
        proof.frame(&mut scene, t, &viewer, 0.25);
        t += 1.0 / 90.0;
    }
    let info = scene.wave_field_info(field).unwrap();
    eprintln!("wave field after 2 s: {info:?}");
    assert!(info.steps_taken > 200, "{info:?}");
    proof.capture(&mut scene, t, &viewer, 0.7, "water-1-pond-waves-refraction-reflections");
    // The water's statistics of that frame: one surface drawn, a capture per eye of the eye
    // pass's size, the grid's vertices.
    let stats = scene.water_stats();
    let (w, h) = proof.eye_size(0.7);
    assert_eq!((stats.surfaces, stats.drawn, stats.captures, stats.vertices), (1, 1, 2, 6 * 160 * 160), "{stats:?}");
    assert_eq!((stats.capture_width, stats.capture_height), (w, h), "{stats:?}");
    let low = head(Vec3::new(-0.5, 1.0, -0.6), 0.1, -0.12);
    proof.capture(&mut scene, t + 1.0 / 90.0, &low, 0.7, "water-2-low-reflections-of-the-pillar");
    let down = head(Vec3::new(-0.4, 2.2, -2.4), 0.0, -1.0);
    proof.capture(&mut scene, t + 2.0 / 90.0, &down, 0.7, "water-3-looking-down-caustics-depth");
    proof.measure(&mut scene, "same + water surface (wave field 256x192, 6 swell waves, grid 160, default look: 2 captures a frame)", t, 120, 1.0, |_| viewer);

    // The sun's cascaded shadows on the water's glints and caustics.
    scene.set_shadows(ShadowSettings { sun: true, ..ShadowSettings::default() });
    proof.capture(&mut scene, t + 3.0 / 90.0, &viewer, 0.7, "water-4-sun-shadows");
    proof.measure(&mut scene, "same + sun shadows (default)", t, 120, 1.0, |_| viewer);
    scene.set_shadows(ShadowSettings::default());

    // A cheaper look: no screen-space reflections, no caustics.
    scene.set_water_surface(pond_id, &WaterSurface { look: WaterLook { screen_reflections: false, caustics: None, ..WaterLook::default() }, ..surface.clone() });
    proof.measure(&mut scene, "same, water without screen reflections or caustics", t, 120, 1.0, |_| viewer);
    scene.set_water_surface(pond_id, &WaterSurface { look: WaterLook { screen_reflections: false, ..WaterLook::default() }, ..surface.clone() });
    proof.measure(&mut scene, "same, water with caustics, without screen reflections", t, 120, 1.0, |_| viewer);
    scene.set_water_surface(pond_id, &WaterSurface { look: WaterLook { caustics: None, ..WaterLook::default() }, ..surface.clone() });
    proof.measure(&mut scene, "same, water with screen reflections, without caustics", t, 120, 1.0, |_| viewer);
    scene.set_water_surface(pond_id, &WaterSurface { look: WaterLook { screen_reflections: false, caustics: None, ..WaterLook::default() }, ..surface.clone() });
    proof.measure(&mut scene, "same, water without screen reflections or caustics, at render scale 0.75", t, 120, 0.75, |_| viewer);

    // A pond shaped by a coverage mask (an ellipse with a soft edge) instead of the rectangle.
    let coverage = WaterCoverage::ellipse(128, 96, 0.15);
    let mask = scene.create_water_mask(&coverage).unwrap();
    scene.set_water_surface(pond_id, &WaterSurface { mask: Some(WaterMask::of_coverage(mask, &coverage)), ..surface.clone() });
    proof.capture(&mut scene, t + 4.0 / 90.0, &viewer, 0.7, "water-5-masked-ellipse");
    assert!(scene.destroy_water_surface(pond_id));
    proof.capture(&mut scene, t + 5.0 / 90.0, &viewer, 0.7, "water-6-removed");
    let stats = scene.water_stats();
    assert_eq!((stats.surfaces, stats.captures, stats.vertices, stats.capture_width), (0, 0, 0, 0), "{stats:?}");
    assert!(scene.destroy_wave_field(field) && scene.destroy_water_mask(mask));
}
