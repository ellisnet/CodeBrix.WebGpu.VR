//! GPU proof of animated textures and sprite canvases: an animated texture
//! on a cube whose frame follows the scene time; a sprite canvas (shapes, a rotated atlas region,
//! Doto text, the animated texture) shown on an upright quad in the world as a panel would show
//! it; the canvas drawn again only when its list changes or its animated texture advances; costs.

mod support;

use codebrix_hmd_gpu::text::Font;
use codebrix_hmd_graphics::glam::{Affine2, Mat4, Quat, Vec2, Vec3};
use codebrix_hmd_graphics::{AnimatedTextureOptions, AnimationLoopMode, BlendPreset, CircleOptions, Color4, Fog, LitMaterial, MeshShapes, RectangleF, Scene, SceneOptions, SpriteCanvasOptions, SpriteList, TextureOptions};
use support::{head, proof};

/// Frame `k` of a 64 x 64 four-frame animation: a coloured field with a white bar at row block k
/// and k + 1 dots (so the frame shown can be read off a capture).
fn frame(k: usize) -> Vec<u8> {
    let colours = [[200u8, 40, 40], [40, 170, 60], [40, 80, 200], [210, 170, 30]];
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let bar = y / 16 == k;
            let dot = (0..=k).any(|d| (x as i32 - (10 + d as i32 * 14)).pow(2) + (y as i32 - 8 - if k == 0 { 16 } else { 0 }).pow(2) < 25);
            let c = if bar && !dot { [255, 255, 255] } else if dot { [20, 20, 20] } else { colours[k] };
            pixels.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    pixels
}

/// A 64 x 64 atlas of four 32 x 32 cells (red, green, blue, white checker).
fn atlas() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let c = match (x / 32, y / 32) {
                (0, 0) => [230, 60, 60, 255],
                (1, 0) => [60, 200, 90, 255],
                (0, 1) => [70, 110, 230, 255],
                _ => if (x / 4 + y / 4) % 2 == 0 { [255, 255, 255, 255] } else { [30, 30, 30, 255] },
            };
            pixels.extend_from_slice(&c);
        }
    }
    pixels
}

fn upright(center: Vec3, width: f32, height: f32) -> (codebrix_hmd_graphics::MeshData, Mat4) {
    (MeshShapes::plane(width, height, None, 1.0), Mat4::from_rotation_translation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), center))
}

/// The canvas's list: a panel background and border, circles, lines, a triangle, atlas regions
/// (one rotated), the animated texture, and two lines of Doto text; `turn` turns the rotated
/// sprite (radians).
fn panel_list(font: &Font, atlas: codebrix_hmd_graphics::TextureId, animated: codebrix_hmd_graphics::TextureId, turn: f32) -> SpriteList {
    let mut list = SpriteList::new(Affine2::IDENTITY, BlendPreset::AlphaBlend);
    list.fill_rectangle(RectangleF::new(0.0, 0.0, 640.0, 400.0), Color4::new(0.02, 0.025, 0.04, 1.0));
    list.draw_rectangle(RectangleF::new(6.0, 6.0, 628.0, 388.0), Color4::new(0.9, 0.7, 0.15, 1.0), 4.0);
    list.draw_text(font, "SPRITES ON A PANEL", 44.0, Vec2::new(28.0, 66.0), Color4::new(1.0, 0.85, 0.25, 1.0));
    list.draw_text(font, "shapes, atlas, animation", 26.0, Vec2::new(30.0, 104.0), Color4::new(0.8, 0.85, 0.95, 1.0));
    list.fill_circle(Vec2::new(90.0, 200.0), 48.0, Color4::new(0.15, 0.55, 0.9, 1.0), 0);
    list.draw_circle(Vec2::new(90.0, 200.0), 60.0, Color4::WHITE, CircleOptions { thickness: 3.0, segments: 0 });
    list.fill_triangle(Vec2::new(170.0, 250.0), Vec2::new(230.0, 140.0), Vec2::new(290.0, 250.0), Color4::new(0.9, 0.3, 0.2, 1.0));
    for i in 0..6 {
        list.draw_line(Vec2::new(30.0, 290.0 + i as f32 * 14.0), Vec2::new(300.0, 300.0 + i as f32 * 10.0), Color4::new(0.3 + i as f32 * 0.12, 0.9, 0.5, 1.0), 1.0 + i as f32);
    }
    // Atlas cells: red, green, blue side by side; the checker rotated about its centre.
    for (i, cell) in [(0.0, 0.0), (32.0, 0.0), (0.0, 32.0)].iter().enumerate() {
        list.draw_region(atlas, RectangleF::new(330.0 + i as f32 * 70.0, 140.0, 60.0, 60.0), RectangleF::new(cell.0, cell.1, 32.0, 32.0), Color4::WHITE);
    }
    list.push_transform(Affine2::from_translation(Vec2::new(0.0, 10.0)));
    list.draw_rotated(atlas, Vec2::new(380.0, 300.0), RectangleF::new(32.0, 32.0, 32.0, 32.0), Color4::WHITE, turn, Vec2::new(16.0, 16.0), Vec2::splat(2.5));
    assert!(list.pop_transform());
    list.draw(animated, RectangleF::new(470.0, 230.0, 140.0, 140.0), Color4::WHITE);
    list
}

#[test]
fn animated_textures_and_sprite_canvases_are_drawn_once_and_shown_in_both_eyes() {
    let Some(mut proof) = proof() else { return };
    let mut scene = Scene::new(&proof.gpu, SceneOptions::default());
    scene.set_fog(Fog { color: Vec3::new(0.55, 0.62, 0.7), start: 30.0, end: 120.0, max_amount: 0.8 });
    let viewer = head(Vec3::new(0.0, 1.6, 0.0), 0.0, -0.05);
    let floor = scene.create_mesh(&MeshShapes::plane(8.0, 8.0, None, 1.0)).unwrap();
    let grey = scene.create_material(&LitMaterial::new(Color4::new(0.35, 0.36, 0.34, 1.0))).unwrap();
    scene.create_mesh_instance(floor, grey, Mat4::from_translation(Vec3::new(0.0, 0.0, -3.0)));
    proof.measure(&mut scene, "sprite scene base: floor, sky", 0.0, 120, 1.0, |_| viewer);

    // An animated texture on a cube: 4 frames of 0.25 s, looping.
    let frames: Vec<Vec<u8>> = (0..4).map(frame).collect();
    let refs: Vec<&[u8]> = frames.iter().map(|f| f.as_slice()).collect();
    let animated = scene.create_animated_texture(64, 64, &refs, &AnimatedTextureOptions { default_frame_duration: 0.25, mipmaps: true, ..AnimatedTextureOptions::default() }).unwrap();
    let info = scene.animated_texture_info(animated).unwrap();
    assert_eq!((info.frame_count, info.total_duration, info.streamed), (4, 1.0, false));
    assert_eq!(scene.animated_texture_frame_index(animated, 0.6), Some(2));
    let cube = scene.create_mesh(&MeshShapes::cube(0.5, None)).unwrap();
    let animated_material = scene.create_material(&LitMaterial { texture: Some(animated), unlit: true, ..LitMaterial::new(Color4::WHITE) }).unwrap();
    scene.create_mesh_instance(cube, animated_material, Mat4::from_rotation_translation(Quat::from_rotation_y(0.5), Vec3::new(1.15, 1.2, -2.4)));
    assert!(scene.update_texture(animated, None, &frames[0]).is_err(), "an animated texture is not written");

    // A sprite canvas shown on an upright quad, as a panel would show it.
    let font = Font::from_bytes(support::doto_bytes()).unwrap();
    let atlas_texture = scene.create_texture(64, 64, &atlas(), &TextureOptions { mipmaps: false, ..TextureOptions::default() }).unwrap();
    let canvas = scene.create_sprite_canvas(&SpriteCanvasOptions { width: 640, height: 400, ..SpriteCanvasOptions::default() }).unwrap();
    scene.set_sprites(canvas, &panel_list(&font, atlas_texture, animated, 0.0)).unwrap();
    let canvas_texture = scene.sprite_canvas_texture(canvas).unwrap();
    assert!(scene.texture_view(canvas_texture).is_some());
    let panel_material = scene.create_material(&LitMaterial { texture: Some(canvas_texture), unlit: true, ..LitMaterial::new(Color4::WHITE) }).unwrap();
    let (mesh, world) = upright(Vec3::new(-0.35, 1.45, -2.2), 1.28, 0.8);
    let quad = scene.create_mesh(&mesh).unwrap();
    scene.create_mesh_instance(quad, panel_material, world);

    // At 0.1 s the animation shows frame 0; at 0.6 s frame 2 (in the cube AND on the canvas).
    proof.frame(&mut scene, 0.0, &viewer, 0.25);
    proof.capture(&mut scene, 0.1, &viewer, 0.7, "sprites-1-canvas-and-animated-frame-0");
    assert_eq!(scene.animated_texture_info(animated).unwrap().frame_shown, 0);
    proof.capture(&mut scene, 0.6, &viewer, 0.7, "sprites-2-animated-frame-2");
    assert_eq!(scene.animated_texture_info(animated).unwrap().frame_shown, 2);
    // A new list (the checker turned): the canvas is drawn again.
    scene.set_sprites(canvas, &panel_list(&font, atlas_texture, animated, 0.6)).unwrap();
    let near = head(Vec3::new(-0.3, 1.5, -1.3), 0.0, -0.02);
    proof.capture(&mut scene, 0.85, &near, 0.7, "sprites-3-close-up-new-list-frame-3");
    assert!(scene.set_sprites(canvas, &{
        let mut bad = SpriteList::default();
        bad.draw(codebrix_hmd_graphics::TextureId::from_bits(u64::MAX), RectangleF::new(0.0, 0.0, 1.0, 1.0), Color4::WHITE);
        bad
    }).is_err());

    // Costs: the animation advancing (a GPU copy at each frame change, the canvas drawn again at
    // each of them), then the canvas redrawn EVERY frame (a new list each frame), then still.
    proof.measure(&mut scene, "same + animated cube + 640x400 canvas (redrawn at each animation frame, 4 per s)", 1.0, 120, 1.0, |_| viewer);
    scene.set_animated_texture_loop_mode(animated, AnimationLoopMode::Once);
    proof.measure(&mut scene, "same, animation finished (Once): canvas never redrawn", 10.0, 120, 1.0, |_| viewer);
    // A changed clear colour each frame draws the whole canvas again every frame.
    proof.measure_with(&mut scene, "same, canvas redrawn every frame (640x400, 4x MSAA, 75 quads)", 20.0, 120, 1.0, |_| viewer, |scene, i| {
        scene.set_sprite_canvas_clear(canvas, Color4::new(0.0, 0.0, (i % 2) as f32 * 0.01, 1.0));
    });
    assert!(scene.destroy_sprite_canvas(canvas));
    assert!(scene.sprite_canvas_texture(canvas).is_none());
    assert!(scene.destroy_texture(animated));
    assert!(scene.animated_texture_info(animated).is_none());
}
