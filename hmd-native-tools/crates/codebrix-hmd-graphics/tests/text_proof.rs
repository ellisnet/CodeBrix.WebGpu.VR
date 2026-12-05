//! GPU proof: text in the world, both eyes. A paragraph in Doto (laid out and drawn into a
//! picture by codebrix-hmd-gpu's text facility) and a line in the runtime's built-in 5 x 7 dot
//! font are shown as textured, unlit quads 2 m in front of the viewer; a third text with a
//! transparent background is alpha-blended over a coloured quad. The capture is
//! `text-1-doto-and-dot-font.png`; the cost of the text quads is measured.

mod support;

use codebrix_hmd_gpu::text::{Font, ParagraphOptions, TextAlign, TextImageOptions, layout_paragraph, render_paragraph};
use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec3};
use codebrix_hmd_graphics::{Color4, Fog, LitAlphaMode, LitMaterial, MeshShapes, Scene, SceneOptions, TextureOptions};
use support::{dot_font, head, proof};

/// A quad facing +Z (towards a viewer looking along -Z), `width` x `height` metres, centred at
/// `center`: the plane shape stood up (its texture's top row at the top).
fn upright(center: Vec3, width: f32, height: f32) -> (codebrix_hmd_graphics::MeshData, Mat4) {
    (MeshShapes::plane(width, height, None, 1.0), Mat4::from_rotation_translation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), center))
}

#[test]
fn text_is_drawn_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    scene.set_fog(Fog { color: Vec3::new(0.62, 0.7, 0.72), start: 30.0, end: 120.0, max_amount: 0.8 });

    // Doto: a paragraph, centred, yellow on a dark plate (the game's HUD colours).
    let font = Font::from_bytes(support::doto_bytes()).unwrap();
    let paragraph = layout_paragraph(&font, "SCORE 0\nFIND ANIMALS BY THEIR SOUND", 64.0, &ParagraphOptions { width: 900.0, align: TextAlign::Center, ..ParagraphOptions::default() });
    let doto = render_paragraph(&font, &paragraph, &TextImageOptions { color: [255, 214, 64, 255], background: [24, 26, 34, 255], padding: 24, width: Some(960), ..TextImageOptions::default() });
    let doto_texture = scene.create_texture(doto.width, doto.height, &doto.pixels, &TextureOptions::default()).unwrap();
    let doto_material = scene.create_material(&LitMaterial { texture: Some(doto_texture), unlit: true, ..LitMaterial::new(Color4::WHITE) }).unwrap();
    let height = 0.9 * doto.height as f32 / doto.width as f32;
    let (mesh, world) = upright(Vec3::new(-0.05, 1.85, -2.0), 0.9, height);
    let quad = scene.create_mesh(&mesh).unwrap();
    scene.create_mesh_instance(quad, doto_material, world);

    // The dot font: white on blue.
    let (w, h, pixels) = dot_font::dot_text_image("Dot font: HOLD MENU", 6, [255, 255, 255, 255], [40, 70, 160, 255]);
    let dot_texture = scene.create_texture(w, h, &pixels, &TextureOptions::default()).unwrap();
    let dot_material = scene.create_material(&LitMaterial { texture: Some(dot_texture), unlit: true, ..LitMaterial::new(Color4::WHITE) }).unwrap();
    let (mesh, world) = upright(Vec3::new(-0.05, 1.35, -2.0), 0.8, 0.8 * h as f32 / w as f32);
    let dot_quad = scene.create_mesh(&mesh).unwrap();
    scene.create_mesh_instance(dot_quad, dot_material, world);

    // Transparent text blended over a lit red box.
    let plain = layout_paragraph(&font, "Blended", 72.0, &ParagraphOptions::default());
    let blended = render_paragraph(&font, &plain, &TextImageOptions { color: [255, 255, 255, 255], padding: 8, ..TextImageOptions::default() });
    let blended_texture = scene.create_texture(blended.width, blended.height, &blended.pixels, &TextureOptions::default()).unwrap();
    let blended_material = scene.create_material(&LitMaterial { texture: Some(blended_texture), unlit: true, alpha_mode: LitAlphaMode::Blend, ..LitMaterial::new(Color4::WHITE) }).unwrap();
    let (mesh, world) = upright(Vec3::new(-0.05, 0.95, -1.95), 0.5, 0.5 * blended.height as f32 / blended.width as f32);
    let blended_quad = scene.create_mesh(&mesh).unwrap();
    scene.create_mesh_instance(blended_quad, blended_material, world);
    let cube = scene.create_mesh(&MeshShapes::box_shape(Vec3::new(0.6, 0.2, 0.1), None)).unwrap();
    let red = scene.create_material(&LitMaterial::new(Color4::new(0.7, 0.1, 0.08, 1.0))).unwrap();
    scene.create_mesh_instance(cube, red, Mat4::from_translation(Vec3::new(-0.05, 0.95, -2.02)));

    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.05);
    proof.capture(&mut scene, 0.0, &viewer, 0.7, "text-1-doto-and-dot-font");
    assert_eq!(scene.stats().meshes_drawn, 4);
    proof.measure(&mut scene, "text: 3 text quads + 1 box (meshes, unlit textures, one blended)", 0.0, 120, 1.0, |_| viewer);
}

#[test]
fn an_empty_scene_costs_the_sky() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, 0.0);
    proof.capture(&mut scene, 0.0, &viewer, 0.7, "baseline-sky-only");
    proof.measure(&mut scene, "baseline: sky gradient only (clear + sky pass)", 0.0, 120, 1.0, |_| viewer);
}
