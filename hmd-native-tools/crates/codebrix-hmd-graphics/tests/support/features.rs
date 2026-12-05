//! A hand-built model for the advanced model features, each part visibly
//! wrong when its feature is wrong:
//! - "blob": a 16 x 16 grid with two MORPH TARGETS (a bulge forward, a twist sideways) and a
//!   clip "breathe" animating their weights;
//! - "plate": a plate whose base colour checker uses TEXCOORD_0 tiled 4 x 4 by its slot transform
//!   while its emissive stripes use TEXCOORD_1 (a quarter turn of the first set) with no
//!   transform: per-slot transforms and the second set;
//! - "tower": a skin of 300 joints; the box at the top is weighted to joint 299 only, 0.4 m above
//!   the others (8-bit joint numbers would clamp it to joint 255: the box would sink 0.4 m into
//!   the post); the clip "lean" moves and turns joint 299;
//! - "arm": an L-shaped bar (asymmetric, so a mirrored instance is told apart).

#![allow(dead_code)]

use std::sync::Arc;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use codebrix_hmd_graphics::{AnimationInterpolation, AnimationPath, MipLevel, ModelAnimation, ModelAnimationChannel, ModelData, ModelMaterial, ModelMesh, ModelMorphTarget, ModelNode, ModelPrimitive, ModelSkin, ModelSkinVertex, ModelTextureSlot, ModelVertex, NodeTransform, SamplerInfo, TextureData};

fn vertex(position: Vec3, normal: Vec3, uv: Vec2, uv1: Vec2) -> ModelVertex {
    ModelVertex { position, normal, tangent: [0.0; 4], tex_coord0: uv, tex_coord1: uv1, color: [65535; 4] }
}

fn node(index: usize, name: &str, parent: Option<usize>, children: Vec<usize>, mesh: Option<usize>, skin: Option<usize>, translation: Vec3) -> ModelNode {
    let rest = NodeTransform::new(translation, Quat::IDENTITY, Vec3::ONE);
    ModelNode { index, name: Some(name.to_string()), parent, children, mesh, skin, default_transform: rest, has_fixed_matrix: false, local_matrix: rest.to_matrix(), default_morph_weights: Vec::new(), in_scene: true }
}

fn boxed(c: Vec3, h: Vec3, v: &mut Vec<ModelVertex>, i: &mut Vec<u32>) {
    let base = v.len() as u32;
    for (n, u, w) in [(Vec3::X, Vec3::NEG_Z, Vec3::Y), (Vec3::NEG_X, Vec3::Z, Vec3::Y), (Vec3::Y, Vec3::X, Vec3::NEG_Z), (Vec3::NEG_Y, Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X, Vec3::Y), (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y)] {
        let first = v.len() as u32 - base;
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            v.push(vertex(c + (n + u * s + w * t) * h, n, Vec2::new((s + 1.0) * 0.5, (1.0 - t) * 0.5), Vec2::ZERO));
        }
        i.extend_from_slice(&[base + first, base + first + 1, base + first + 2, base + first, base + first + 2, base + first + 3]);
    }
}

fn material(index: i32, name: &str, color: Vec4) -> ModelMaterial {
    let mut m = ModelMaterial::new(index, Some(name.into()));
    (m.base_color_factor, m.metallic_factor, m.roughness_factor) = (color, 0.0, 0.6);
    m
}

fn bounds(v: &[ModelVertex]) -> (Vec3, Vec3) {
    v.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), x| (a.min(x.position), b.max(x.position)))
}

pub fn features_model() -> ModelData {
    let (mut vertices, mut indices, mut skin_vertices) = (Vec::<ModelVertex>::new(), Vec::<u32>::new(), Vec::<ModelSkinVertex>::new());
    let mut meshes = Vec::new();
    let push = |vertices: &mut Vec<ModelVertex>, indices: &mut Vec<u32>, v: Vec<ModelVertex>, i: Vec<u32>, material: usize, skin_base: Option<u32>, targets: Vec<ModelMorphTarget>, uv1: bool| {
        let (min, max) = bounds(&v);
        let p = ModelPrimitive { index: 0, material: Some(material), first_index: indices.len() as u32, index_count: i.len() as u32, base_vertex: vertices.len() as u32, vertex_count: v.len() as u32, skin_base_vertex: skin_base, bounds_min: min, bounds_max: max, has_vertex_colors: false, has_tex_coord1: uv1, has_tangents: false, tangents_generated: false, normals_generated: false, morph_targets: targets };
        vertices.extend(v);
        indices.extend(i);
        p
    };
    // blob: a 16 x 16 grid 0.8 m wide facing +Z; target 0 bulges the middle 0.25 m forward,
    // target 1 shears the top 0.2 m to the right.
    let n = 16;
    let (mut v, mut i) = (Vec::new(), Vec::new());
    let (mut bulge, mut shear) = (Vec::new(), Vec::new());
    for y in 0..=n {
        for x in 0..=n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            v.push(vertex(Vec3::new(fx * 0.8 - 0.4, fy * 0.8, 0.0), Vec3::Z, Vec2::new(fx, 1.0 - fy), Vec2::ZERO));
            let r = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
            bulge.push(Vec3::new(0.0, 0.0, 0.25 * (1.0 - (r * 2.0).min(1.0))));
            shear.push(Vec3::new(0.2 * fy, 0.0, 0.0));
        }
    }
    for y in 0..n {
        for x in 0..n {
            let a = (y * (n + 1) + x) as u32;
            let (b, c, d) = (a + 1, a + n as u32 + 2, a + n as u32 + 1);
            i.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    let targets = vec![ModelMorphTarget { position_deltas: bulge, normal_deltas: Vec::new(), tangent_deltas: Vec::new() }, ModelMorphTarget { position_deltas: shear, normal_deltas: Vec::new(), tangent_deltas: Vec::new() }];
    let blob = push(&mut vertices, &mut indices, v, i, 0, None, targets, false);
    meshes.push(ModelMesh { index: 0, name: Some("blob".into()), primitives: vec![blob], default_morph_weights: vec![0.0, 0.0] });

    // plate: 0.8 m square facing +Z; TEXCOORD_1 is TEXCOORD_0 turned a quarter.
    let mut v = Vec::new();
    for (x, y) in [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        v.push(vertex(Vec3::new(x * 0.8 - 0.4, y * 0.8, 0.0), Vec3::Z, Vec2::new(x, 1.0 - y), Vec2::new(1.0 - y, x)));
    }
    let plate = push(&mut vertices, &mut indices, v, vec![0, 1, 2, 0, 2, 3], 1, None, Vec::new(), true);
    meshes.push(ModelMesh { index: 1, name: Some("plate".into()), primitives: vec![plate], default_morph_weights: Vec::new() });

    // tower: a thin post (weighted to joint 0) and a box at the top (weighted to joint 299).
    let (mut v, mut i) = (Vec::new(), Vec::new());
    boxed(Vec3::new(0.5, 0.9, 0.0), Vec3::new(0.03, 0.3, 0.03), &mut v, &mut i);
    let post = v.len();
    boxed(Vec3::new(0.5, 1.3, 0.0), Vec3::splat(0.1), &mut v, &mut i);
    for k in 0..v.len() {
        let joint = if k < post { 0 } else { 299 };
        skin_vertices.push(ModelSkinVertex { joints: [joint, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] });
    }
    let tower = push(&mut vertices, &mut indices, v, i, 2, Some(0), Vec::new(), false);
    meshes.push(ModelMesh { index: 2, name: Some("tower".into()), primitives: vec![tower], default_morph_weights: Vec::new() });

    // arm: an L - a bar up and a bar to the right at its top.
    let (mut v, mut i) = (Vec::new(), Vec::new());
    boxed(Vec3::new(0.0, 0.35, 0.0), Vec3::new(0.05, 0.35, 0.05), &mut v, &mut i);
    boxed(Vec3::new(0.2, 0.65, 0.0), Vec3::new(0.2, 0.05, 0.05), &mut v, &mut i);
    let arm = push(&mut vertices, &mut indices, v, i, 3, None, Vec::new(), false);
    meshes.push(ModelMesh { index: 3, name: Some("arm".into()), primitives: vec![arm], default_morph_weights: Vec::new() });

    // Nodes: 0 root; 1 blob; 2 plate; 3 tower mesh node (skinned); 4 arm; 5..=304 the joints
    // (a chain; every joint at its parent's place except joint 299, 0.4 m above joint 298).
    let mut nodes = vec![node(0, "root", None, vec![1, 2, 3, 4, 5], None, None, Vec3::ZERO)];
    nodes.push(node(1, "blob", Some(0), Vec::new(), Some(0), None, Vec3::new(-1.5, 0.6, 0.0)));
    nodes.push(node(2, "plate", Some(0), Vec::new(), Some(1), None, Vec3::new(-0.5, 0.6, 0.0)));
    nodes.push(node(3, "tower", Some(0), Vec::new(), Some(2), Some(0), Vec3::ZERO));
    nodes.push(node(4, "arm", Some(0), Vec::new(), Some(3), None, Vec3::new(1.4, 0.6, 0.0)));
    for j in 0..300 {
        let index = 5 + j;
        let children = if j < 299 { vec![index + 1] } else { Vec::new() };
        let place = if j == 0 { Vec3::new(0.5, 0.6, 0.0) } else if j == 299 { Vec3::new(0.0, 0.4, 0.0) } else { Vec3::ZERO };
        nodes.push(node(index, &format!("j{j}"), Some(if j == 0 { 0 } else { index - 1 }), children, None, None, place));
    }
    // Inverse binds: the inverse of each joint's rest place (the tower is modelled where it
    // stands at rest: joints 0..298 at (0.5, 0.6, 0), joint 299 at (0.5, 1.0, 0)).
    let binds: Vec<Mat4> = (0..300).map(|j| Mat4::from_translation(if j == 299 { Vec3::new(-0.5, -1.0, 0.0) } else { Vec3::new(-0.5, -0.6, 0.0) })).collect();
    let skin = ModelSkin { index: 0, name: Some("tower".into()), joints: (5..305).collect(), inverse_bind_matrices: binds, skeleton: Some(5) };

    // Textures: a red/cream checker (base colour) and blue/black stripes (emissive).
    let texture = |name: &str, f: &dyn Fn(u32, u32) -> [u8; 4]| {
        let mut px = Vec::new();
        for y in 0..8 {
            for x in 0..8 {
                px.extend_from_slice(&f(x, y));
            }
        }
        Arc::new(TextureData::new(name.into(), None, true, (8, 8), MipLevel { width: 8, height: 8, pixels: px }, None))
    };
    let checker = texture("checker", &|x, y| if (x / 2 + y / 2) % 2 == 0 { [220, 40, 30, 255] } else { [240, 230, 210, 255] });
    let stripes = texture("stripes", &|x, _| if x < 4 { [40, 120, 255, 255] } else { [0, 0, 0, 255] });

    let mut plate_material = material(1, "plate", Vec4::ONE);
    plate_material.base_color_texture = ModelTextureSlot { texture: Some(0), sampler: Some(0), transform: [4.0, 0.0, 0.0, 4.0, 0.0, 0.0], has_transform: true, texture_index: 0, ..ModelTextureSlot::EMPTY };
    plate_material.emissive_texture = ModelTextureSlot { texture: Some(1), sampler: Some(0), tex_coord: 1, texture_index: 1, ..ModelTextureSlot::EMPTY };
    (plate_material.emissive_factor, plate_material.emissive_strength) = (Vec3::ONE, 0.8);

    let channel = |node: usize, path: AnimationPath, times: &[f32], values: Vec<f32>, components: usize| ModelAnimationChannel { node, path, interpolation: AnimationInterpolation::Linear, times: times.to_vec(), values, component_count: components };
    let breathe = ModelAnimation { index: 0, name: Some("breathe".into()), channels: vec![channel(1, AnimationPath::Weights, &[0.0, 1.0, 2.0], vec![0.0, 0.0, 1.0, 1.0, 0.0, 0.0], 2)] };
    let lean_values: Vec<f32> = [0.0f32, 0.6, 0.0].iter().flat_map(|a| Quat::from_rotation_z(*a).to_array()).collect();
    let lean = ModelAnimation { index: 1, name: Some("lean".into()), channels: vec![channel(5 + 299, AnimationPath::Rotation, &[0.0, 1.0, 2.0], lean_values, 4), channel(5 + 298, AnimationPath::Translation, &[0.0, 1.0, 2.0], vec![0.0, 0.0, 0.0, -0.3, 0.0, 0.0, 0.0, 0.0, 0.0], 3)] };

    ModelData {
        name: "features".into(),
        vertices,
        indices,
        skin_vertices,
        meshes,
        materials: vec![material(0, "blob", Vec4::new(0.3, 0.7, 0.9, 1.0)), plate_material, material(2, "tower", Vec4::new(0.9, 0.8, 0.2, 1.0)), material(3, "arm", Vec4::new(0.8, 0.3, 0.7, 1.0))],
        default_material: ModelMaterial::new(-1, Some("default".into())),
        nodes,
        root_nodes: vec![0],
        skins: vec![skin],
        animations: vec![breathe, lean],
        textures: vec![checker, stripes],
        samplers: vec![SamplerInfo::default()],
        extensions_used: Vec::new(),
        warnings: Vec::new(),
    }
}
