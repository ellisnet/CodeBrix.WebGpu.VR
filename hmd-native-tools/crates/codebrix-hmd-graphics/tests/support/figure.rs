//! A hand-built test model with what the model path must carry: a SKINNED stalk (a square tube
//! of 8 segments on a chain of 4 joints, bent by the clip "sway"), a NODE-ANIMATED cube on a
//! child node (turned by "spin"), a once-clip "nod" (1 s: the cube dips and comes back), a
//! textured base plate (a 4 x 4 checker texture, alpha-tested corners) and an emissive gem.
//! Built as model data in the test, written to a CBMD blob by the test writer and read back by
//! the library's reader, so a GPU proof goes through exactly the path a managed model takes.

#![allow(dead_code)]

use std::sync::Arc;

use codebrix_hmd_graphics::glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use codebrix_hmd_graphics::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, MipLevel, ModelAnimation, ModelAnimationChannel, ModelData, ModelMaterial, ModelMesh, ModelNode, ModelPrimitive, ModelSkin, ModelSkinVertex, ModelTextureSlot, ModelVertex, NodeTransform, SamplerInfo, TextureData};

fn vertex(position: Vec3, normal: Vec3, uv: Vec2) -> ModelVertex {
    ModelVertex { position, normal, tangent: [0.0; 4], tex_coord0: uv, tex_coord1: Vec2::ZERO, color: [65535; 4] }
}

fn node(index: usize, name: &str, parent: Option<usize>, children: Vec<usize>, mesh: Option<usize>, skin: Option<usize>, translation: Vec3) -> ModelNode {
    let rest = NodeTransform::new(translation, Quat::IDENTITY, Vec3::ONE);
    ModelNode { index, name: Some(name.to_string()), parent, children, mesh, skin, default_transform: rest, has_fixed_matrix: false, local_matrix: rest.to_matrix(), default_morph_weights: Vec::new(), in_scene: true }
}

/// A box's 24 vertices and 36 indices (outward faces), centred at `c` with half-size `h`.
fn box_geometry(c: Vec3, h: Vec3, out_v: &mut Vec<ModelVertex>, out_i: &mut Vec<u32>) {
    let base = out_v.len() as u32;
    for (n, u, v) in [(Vec3::X, Vec3::NEG_Z, Vec3::Y), (Vec3::NEG_X, Vec3::Z, Vec3::Y), (Vec3::Y, Vec3::X, Vec3::NEG_Z), (Vec3::NEG_Y, Vec3::X, Vec3::Z), (Vec3::Z, Vec3::X, Vec3::Y), (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y)] {
        let first = out_v.len() as u32 - base;
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            out_v.push(vertex(c + (n + u * s + v * t) * h, n, Vec2::new((s + 1.0) * 0.5, (1.0 - t) * 0.5)));
        }
        out_i.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
    }
}

fn channel(node: usize, path: AnimationPath, interpolation: AnimationInterpolation, times: &[f32], values: Vec<f32>) -> ModelAnimationChannel {
    let components = match path {
        AnimationPath::Rotation => 4,
        _ => 3,
    };
    ModelAnimationChannel { node, path, interpolation, times: times.to_vec(), values, component_count: components }
}

/// The test figure (about 1.6 m tall, standing on its base at the origin, facing +Z).
pub fn figure() -> ModelData {
    // Nodes: 0 root; 1..=4 the joints of the stalk (each 0.3 m above its parent); 5 the stalk
    // mesh node (skinned); 6 the cube (child of joint 4); 7 the base plate; 8 the gem.
    const JOINTS: [usize; 4] = [1, 2, 3, 4];
    let mut nodes = vec![node(0, "root", None, vec![1, 5, 7], None, None, Vec3::ZERO)];
    for (k, j) in JOINTS.iter().enumerate() {
        let children = if k + 1 < JOINTS.len() { vec![j + 1] } else { vec![6] };
        nodes.push(node(*j, &format!("joint{k}"), Some(if k == 0 { 0 } else { j - 1 }), children, None, None, Vec3::new(0.0, if k == 0 { 0.1 } else { 0.3 }, 0.0)));
    }
    nodes.push(node(5, "stalk", Some(0), Vec::new(), Some(0), Some(0), Vec3::ZERO));
    nodes.push(node(6, "head", Some(4), vec![8], Some(1), None, Vec3::new(0.0, 0.35, 0.0)));
    nodes.push(node(7, "base", Some(0), Vec::new(), Some(2), None, Vec3::ZERO));
    nodes.push(node(8, "gem", Some(6), Vec::new(), Some(3), None, Vec3::new(0.0, 0.0, 0.26)));

    let (mut vertices, mut indices, mut skin_vertices) = (Vec::new(), Vec::new(), Vec::new());
    let primitive = |vertices: &mut Vec<ModelVertex>, indices: &mut Vec<u32>, material: usize, skinned: Option<u32>, build: &dyn Fn(&mut Vec<ModelVertex>, &mut Vec<u32>)| {
        let (base_vertex, first_index) = (vertices.len() as u32, indices.len() as u32);
        let (mut v, mut i) = (Vec::new(), Vec::new());
        build(&mut v, &mut i);
        let (min, max) = v.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), x: &ModelVertex| (a.min(x.position), b.max(x.position)));
        vertices.extend(v);
        indices.extend(i.iter().copied());
        ModelPrimitive { index: 0, material: Some(material), first_index, index_count: i.len() as u32, base_vertex, vertex_count: vertices.len() as u32 - base_vertex, skin_base_vertex: skinned, bounds_min: min, bounds_max: max, has_vertex_colors: false, has_tex_coord1: false, has_tangents: false, tangents_generated: false, normals_generated: false, morph_targets: Vec::new() }
    };
    // The stalk: 8 rings of a square tube from y 0.1 to y 1.3, each vertex weighted to the two
    // nearest joints (joint k sits at y 0.1 + 0.3 k).
    let stalk_skin_base = 0u32;
    let stalk = primitive(&mut vertices, &mut indices, 0, Some(stalk_skin_base), &|v, i| {
        let rings = 9;
        for r in 0..rings {
            let y = 0.1 + 1.2 * r as f32 / (rings - 1) as f32;
            for (k, (x, z)) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
                let p = Vec3::new(x * 0.08, y, z * 0.08);
                let _ = k;
                v.push(vertex(p, Vec3::new(x, 0.0, z).normalize(), Vec2::new(0.0, y)));
            }
        }
        for r in 0..rings - 1 {
            for k in 0..4u32 {
                let a = r * 4 + k;
                let b = r * 4 + (k + 1) % 4;
                let (c, d) = (a + 4, b + 4);
                i.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    });
    for v in &vertices[stalk.base_vertex as usize..] {
        let t = ((v.position.y - 0.1) / 0.3).clamp(0.0, 2.999);
        let j = t.floor() as u16;
        let f = t - f32::from(j);
        skin_vertices.push(ModelSkinVertex { joints: [j, j + 1, 0, 0], weights: [1.0 - f, f, 0.0, 0.0] });
    }
    let head = primitive(&mut vertices, &mut indices, 1, None, &|v, i| box_geometry(Vec3::ZERO, Vec3::splat(0.2), v, i));
    let base = primitive(&mut vertices, &mut indices, 2, None, &|v, i| box_geometry(Vec3::new(0.0, 0.05, 0.0), Vec3::new(0.45, 0.05, 0.45), v, i));
    let gem = primitive(&mut vertices, &mut indices, 3, None, &|v, i| box_geometry(Vec3::ZERO, Vec3::splat(0.06), v, i));
    let meshes = [("stalk", stalk), ("head", head), ("base", base), ("gem", gem)]
        .into_iter()
        .enumerate()
        .map(|(index, (name, p))| ModelMesh { index, name: Some(name.to_string()), primitives: vec![p], default_morph_weights: Vec::new() })
        .collect();

    // The skin: inverse bind matrices of the joints' rest positions.
    let rest_y = |k: usize| 0.1 + 0.3 * k as f32;
    let skin = ModelSkin { index: 0, name: Some("stalk".into()), joints: JOINTS.to_vec(), inverse_bind_matrices: (0..4).map(|k| Mat4::from_translation(Vec3::new(0.0, -rest_y(k), 0.0))).collect(), skeleton: Some(1) };

    // Materials: green stalk, orange head, checker base (alpha-tested), emissive gem.
    let mut green = ModelMaterial::new(0, Some("stalk".into()));
    (green.base_color_factor, green.metallic_factor, green.roughness_factor) = (Vec4::new(0.2, 0.6, 0.25, 1.0), 0.0, 0.6);
    let mut orange = ModelMaterial::new(1, Some("head".into()));
    (orange.base_color_factor, orange.metallic_factor, orange.roughness_factor) = (Vec4::new(0.95, 0.45, 0.1, 1.0), 0.0, 0.35);
    let mut checker = ModelMaterial::new(2, Some("base".into()));
    (checker.metallic_factor, checker.roughness_factor, checker.alpha_mode, checker.alpha_cutoff) = (0.0, 0.8, MaterialAlphaMode::Mask, 0.5);
    checker.base_color_texture = ModelTextureSlot { texture: Some(0), sampler: Some(0), texture_index: 0, ..ModelTextureSlot::EMPTY };
    let mut glow = ModelMaterial::new(3, Some("gem".into()));
    (glow.base_color_factor, glow.emissive_factor, glow.emissive_strength, glow.metallic_factor) = (Vec4::new(0.2, 0.3, 1.0, 1.0), Vec3::new(0.3, 0.5, 1.0), 2.0, 0.0);

    // A 4 x 4 checker of cream and blue; the four corner texels transparent (alpha-tested out).
    let mut pixels = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            let corner = (x == 0 || x == 3) && (y == 0 || y == 3);
            let c = if (x + y) % 2 == 0 { [235, 225, 200] } else { [40, 70, 160] };
            pixels.extend_from_slice(&[c[0], c[1], c[2], if corner { 0 } else { 255 }]);
        }
    }
    let texture = Arc::new(TextureData::new("checker".into(), None, true, (4, 4), MipLevel { width: 4, height: 4, pixels }, Some(0.5)));
    let nearest = SamplerInfo { mag_filter: codebrix_hmd_graphics::wgpu::FilterMode::Nearest, ..SamplerInfo::default() };

    // Clips: "sway" (2 s loop, each joint bends about Z, a quarter wave behind the one below),
    // "spin" (1.5 s loop, the head turns once about Y), "nod" (1 s, the head dips 0.3 m and back).
    let bend = |phase: f32| -> Vec<f32> { (0..=8).flat_map(|k| Quat::from_rotation_z(0.25 * (k as f32 / 8.0 * std::f32::consts::TAU + phase).sin()).to_array()).collect() };
    let sway_times: Vec<f32> = (0..=8).map(|k| k as f32 * 0.25).collect();
    let sway = ModelAnimation { index: 0, name: Some("sway".into()), channels: (0..4).map(|k| channel(JOINTS[k], AnimationPath::Rotation, AnimationInterpolation::Linear, &sway_times, bend(-(k as f32) * 0.8))).collect() };
    let spin_times = [0.0, 0.375, 0.75, 1.125, 1.5];
    let spin_values: Vec<f32> = (0..5).flat_map(|k| Quat::from_rotation_y(k as f32 * std::f32::consts::FRAC_PI_2).to_array()).collect();
    let spin = ModelAnimation { index: 1, name: Some("spin".into()), channels: vec![channel(6, AnimationPath::Rotation, AnimationInterpolation::Linear, &spin_times, spin_values)] };
    let nod = ModelAnimation { index: 2, name: Some("nod".into()), channels: vec![channel(6, AnimationPath::Translation, AnimationInterpolation::Linear, &[0.0, 0.5, 1.0], vec![0.0, 0.35, 0.0, 0.0, 0.05, 0.25, 0.0, 0.35, 0.0])] };

    let default = ModelMaterial::new(-1, Some("default".into()));
    ModelData {
        name: "figure".into(),
        vertices,
        indices,
        skin_vertices,
        meshes,
        materials: vec![green, orange, checker, glow],
        default_material: default,
        nodes,
        root_nodes: vec![0],
        skins: vec![skin],
        animations: vec![sway, spin, nod],
        textures: vec![texture],
        samplers: vec![nearest],
        extensions_used: Vec::new(),
        warnings: vec!["hand-built test figure".into()],
    }
}
