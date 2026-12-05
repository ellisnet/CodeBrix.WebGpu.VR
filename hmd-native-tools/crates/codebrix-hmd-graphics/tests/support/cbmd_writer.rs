//! A TEST-ONLY writer of the model-data blob ("CBMD" 1.0): the layout the reader of
//! `codebrix_hmd_graphics::cbmd` reads (and the managed `ModelDataWriter` writes), field by field
//! at the reader's offsets. It exists so that the GPU proofs can make blobs without the managed
//! side: from models built in a test, and - through a small converter kept outside the
//! repository (see forest_models_proof.rs) - from the forest game's own assets. It is not part
//! of the library: the
//! shipped path is C# writes, Rust reads.
//!
//! The including file provides a sibling module `model` with the model types (`ModelData`,
//! `ModelMaterial`, `ModelTextureSlot`, `MaterialAlphaMode`, `AnimationPath`,
//! `AnimationInterpolation`), `Vec3` and `wgpu`, so the same writer serves any crate whose model
//! types have these fields.
//!
//! What it does not reproduce: the managed writer's exact byte order of the pools (the reader
//! does not care where a string or list lies); textures are deduplicated by `Arc` identity.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use super::model::{AnimationInterpolation, AnimationPath, MaterialAlphaMode, ModelData, ModelMaterial, ModelTextureSlot};

const NONE: u32 = u32::MAX;

/// A growable record table.
#[derive(Default)]
struct Table {
    size: usize,
    bytes: Vec<u8>,
    count: usize,
}

impl Table {
    fn new(size: usize) -> Table {
        Table { size, bytes: Vec::new(), count: 0 }
    }

    /// A new zeroed record; returns its index.
    fn push(&mut self) -> usize {
        self.bytes.resize(self.bytes.len() + self.size, 0);
        self.count += 1;
        self.count - 1
    }

    fn at(&mut self, record: usize, offset: usize) -> &mut [u8] {
        let start = record * self.size + offset;
        &mut self.bytes[start..]
    }

    fn u32(&mut self, record: usize, offset: usize, value: u32) {
        self.at(record, offset)[..4].copy_from_slice(&value.to_le_bytes());
    }

    fn i32(&mut self, record: usize, offset: usize, value: i32) {
        self.u32(record, offset, value as u32);
    }

    fn f32(&mut self, record: usize, offset: usize, value: f32) {
        self.u32(record, offset, value.to_bits());
    }

    fn f32s(&mut self, record: usize, offset: usize, values: &[f32]) {
        for (i, v) in values.iter().enumerate() {
            self.f32(record, offset + i * 4, *v);
        }
    }

    fn pair(&mut self, record: usize, offset: usize, (a, b): (u32, u32)) {
        self.u32(record, offset, a);
        self.u32(record, offset + 4, b);
    }
}

#[derive(Default)]
struct Pools {
    strings: Vec<u8>,
    u32s: Vec<u32>,
    f32s: Vec<f32>,
}

impl Pools {
    fn string(&mut self, text: Option<&str>) -> (u32, u32) {
        match text {
            None => (NONE, 0),
            Some(t) => {
                let at = self.strings.len() as u32;
                self.strings.extend_from_slice(t.as_bytes());
                (at, t.len() as u32)
            }
        }
    }

    fn u32_list(&mut self, values: impl IntoIterator<Item = u32>) -> (u32, u32) {
        let at = self.u32s.len();
        self.u32s.extend(values);
        (at as u32, (self.u32s.len() - at) as u32)
    }

    fn f32_list(&mut self, values: &[f32]) -> (u32, u32) {
        let at = self.f32s.len();
        self.f32s.extend_from_slice(values);
        (at as u32, values.len() as u32)
    }

    /// A string list: two u32 pool elements (offset, length) per string; the count is the
    /// number of strings.
    fn string_list(&mut self, values: &[String]) -> (u32, u32) {
        let pairs: Vec<(u32, u32)> = values.iter().map(|s| self.string(Some(s))).collect();
        let at = self.u32s.len();
        for (o, l) in pairs {
            self.u32s.push(o);
            self.u32s.push(l);
        }
        (at as u32, values.len() as u32)
    }
}

fn slot(t: &mut Table, r: usize, at: usize, s: &ModelTextureSlot) {
    t.i32(r, at, s.texture.map_or(-1, |v| v as i32));
    t.i32(r, at + 4, s.sampler.map_or(-1, |v| v as i32));
    t.u32(r, at + 8, s.tex_coord);
    t.u32(r, at + 12, u32::from(s.has_transform));
    t.f32s(r, at + 16, &s.transform);
    t.i32(r, at + 40, s.texture_index);
}

fn material(t: &mut Table, p: &mut Pools, m: &ModelMaterial) -> usize {
    let r = t.push();
    let name = p.string(m.name.as_deref());
    t.pair(r, 0, name);
    t.i32(r, 8, m.index);
    t.f32s(r, 12, &m.base_color_factor.to_array());
    slot(t, r, 28, &m.base_color_texture);
    t.f32(r, 72, m.metallic_factor);
    t.f32(r, 76, m.roughness_factor);
    slot(t, r, 80, &m.metallic_roughness_texture);
    slot(t, r, 124, &m.normal_texture);
    t.f32(r, 168, m.normal_scale);
    slot(t, r, 172, &m.occlusion_texture);
    t.f32(r, 216, m.occlusion_strength);
    t.f32s(r, 220, &m.emissive_factor.to_array());
    t.f32(r, 232, m.emissive_strength);
    slot(t, r, 236, &m.emissive_texture);
    t.u32(r, 280, match m.alpha_mode {
        MaterialAlphaMode::Opaque => 0,
        MaterialAlphaMode::Mask => 1,
        MaterialAlphaMode::Blend => 2,
    });
    t.f32(r, 284, m.alpha_cutoff);
    t.u32(r, 288, u32::from(m.double_sided));
    t.u32(r, 292, u32::from(m.unlit));
    t.f32(r, 296, m.index_of_refraction);
    t.f32(r, 300, m.clear_coat_factor);
    t.f32(r, 304, m.clear_coat_roughness);
    t.f32(r, 308, m.specular_factor);
    t.f32s(r, 312, &m.specular_color.to_array());
    t.f32(r, 324, m.transmission_factor);
    let features = p.string_list(&m.approximated_features);
    t.pair(r, 328, features);
    r
}

/// The blob of `models` (each texture once, however many models use it).
pub fn write_models(models: &[&ModelData]) -> Vec<u8> {
    let mut p = Pools::default();
    let mut modl = Table::new(120);
    let mut mesh = Table::new(24);
    let mut prim = Table::new(64);
    let mut mtgt = Table::new(24);
    let mut mtrl = Table::new(336);
    let mut txtr = Table::new(40);
    let mut smpl = Table::new(24);
    let mut node = Table::new(148);
    let mut skin = Table::new(28);
    let mut anim = Table::new(16);
    let mut chan = Table::new(32);
    let (mut vtx, mut idx, mut skv, mut pix) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut textures: HashMap<usize, u32> = HashMap::new();
    for model in models {
        let r = modl.push();
        let name = p.string(Some(&model.name));
        modl.pair(r, 0, name);
        modl.u32(r, 8, vtx.len() as u32);
        modl.u32(r, 12, model.vertices.len() as u32);
        for v in &model.vertices {
            v.write_bytes(&mut vtx);
        }
        let wide = model.indices.iter().any(|i| *i > 0xFFFF);
        modl.u32(r, 16, idx.len() as u32);
        modl.u32(r, 20, model.indices.len() as u32);
        modl.u32(r, 24, if wide { 4 } else { 2 });
        for i in &model.indices {
            if wide {
                idx.extend_from_slice(&i.to_le_bytes());
            } else {
                idx.extend_from_slice(&(*i as u16).to_le_bytes());
            }
        }
        while idx.len() % 4 != 0 {
            idx.push(0);
        }
        modl.u32(r, 28, skv.len() as u32);
        modl.u32(r, 32, model.skin_vertices.len() as u32);
        for s in &model.skin_vertices {
            s.write_bytes(&mut skv);
        }
        // Meshes and their primitives.
        let first_mesh = mesh.count;
        for m in &model.meshes {
            let mr = mesh.push();
            let name = p.string(m.name.as_deref());
            mesh.pair(mr, 0, name);
            let first_prim = prim.count;
            for pr in &m.primitives {
                let q = prim.push();
                prim.i32(q, 0, pr.material.map_or(-1, |v| v as i32));
                prim.u32(q, 4, pr.first_index);
                prim.u32(q, 8, pr.index_count);
                prim.u32(q, 12, pr.base_vertex);
                prim.u32(q, 16, pr.vertex_count);
                prim.i32(q, 20, pr.skin_base_vertex.map_or(-1, |v| v as i32));
                prim.f32s(q, 24, &pr.bounds_min.to_array());
                prim.f32s(q, 36, &pr.bounds_max.to_array());
                let flags = u32::from(pr.has_vertex_colors) | (u32::from(pr.has_tex_coord1) << 1) | (u32::from(pr.has_tangents) << 2) | (u32::from(pr.tangents_generated) << 3) | (u32::from(pr.normals_generated) << 4);
                prim.u32(q, 48, flags);
                let first_target = mtgt.count;
                for target in &pr.morph_targets {
                    let tr = mtgt.push();
                    let flat = |v: &[super::model::Vec3]| v.iter().flat_map(|x| x.to_array()).collect::<Vec<f32>>();
                    let (a, b, c) = (p.f32_list(&flat(&target.position_deltas)), p.f32_list(&flat(&target.normal_deltas)), p.f32_list(&flat(&target.tangent_deltas)));
                    mtgt.pair(tr, 0, a);
                    mtgt.pair(tr, 8, b);
                    mtgt.pair(tr, 16, c);
                }
                prim.pair(q, 52, (first_target as u32, (mtgt.count - first_target) as u32));
            }
            mesh.pair(mr, 8, (first_prim as u32, (prim.count - first_prim) as u32));
            let weights = p.f32_list(&m.default_morph_weights);
            mesh.pair(mr, 16, weights);
        }
        modl.pair(r, 36, (first_mesh as u32, model.meshes.len() as u32));
        // Materials, then the default material.
        let first_material = mtrl.count;
        for m in &model.materials {
            material(&mut mtrl, &mut p, m);
        }
        modl.pair(r, 44, (first_material as u32, model.materials.len() as u32));
        let default = material(&mut mtrl, &mut p, &model.default_material);
        modl.u32(r, 52, default as u32);
        // Nodes.
        let first_node = node.count;
        for n in &model.nodes {
            let nr = node.push();
            let name = p.string(n.name.as_deref());
            node.pair(nr, 0, name);
            node.i32(nr, 8, n.parent.map_or(-1, |v| v as i32));
            let children = p.u32_list(n.children.iter().map(|c| *c as u32));
            node.pair(nr, 12, children);
            node.i32(nr, 20, n.mesh.map_or(-1, |v| v as i32));
            node.i32(nr, 24, n.skin.map_or(-1, |v| v as i32));
            node.f32s(nr, 28, &n.default_transform.translation.to_array());
            node.f32s(nr, 40, &n.default_transform.rotation.to_array());
            node.f32s(nr, 56, &n.default_transform.scale.to_array());
            node.u32(nr, 68, u32::from(n.has_fixed_matrix));
            node.f32s(nr, 72, &n.local_matrix.to_cols_array());
            let weights = p.f32_list(&n.default_morph_weights);
            node.pair(nr, 136, weights);
            node.u32(nr, 144, u32::from(n.in_scene));
        }
        modl.pair(r, 56, (first_node as u32, model.nodes.len() as u32));
        let roots = p.u32_list(model.root_nodes.iter().map(|n| *n as u32));
        modl.pair(r, 64, roots);
        // Skins.
        let first_skin = skin.count;
        for s in &model.skins {
            let sr = skin.push();
            let name = p.string(s.name.as_deref());
            skin.pair(sr, 0, name);
            let joints = p.u32_list(s.joints.iter().map(|j| *j as u32));
            skin.pair(sr, 8, joints);
            let binds: Vec<f32> = s.inverse_bind_matrices.iter().flat_map(|m| m.to_cols_array()).collect();
            let binds = p.f32_list(&binds);
            skin.pair(sr, 16, binds);
            skin.i32(sr, 24, s.skeleton.map_or(-1, |v| v as i32));
        }
        modl.pair(r, 72, (first_skin as u32, model.skins.len() as u32));
        // Animations.
        let first_anim = anim.count;
        for a in &model.animations {
            let ar = anim.push();
            let name = p.string(a.name.as_deref());
            anim.pair(ar, 0, name);
            let first_chan = chan.count;
            for c in &a.channels {
                let cr = chan.push();
                chan.u32(cr, 0, c.node as u32);
                chan.u32(cr, 4, match c.path {
                    AnimationPath::Translation => 0,
                    AnimationPath::Rotation => 1,
                    AnimationPath::Scale => 2,
                    AnimationPath::Weights => 3,
                });
                chan.u32(cr, 8, match c.interpolation {
                    AnimationInterpolation::Step => 0,
                    AnimationInterpolation::Linear => 1,
                    AnimationInterpolation::CubicSpline => 2,
                });
                chan.u32(cr, 12, c.component_count as u32);
                let times = p.f32_list(&c.times);
                chan.pair(cr, 16, times);
                let values = p.f32_list(&c.values);
                chan.pair(cr, 24, values);
            }
            anim.pair(ar, 8, (first_chan as u32, (chan.count - first_chan) as u32));
        }
        modl.pair(r, 80, (first_anim as u32, model.animations.len() as u32));
        // Textures (shared by Arc identity) and samplers.
        let mut list = Vec::new();
        for t in &model.textures {
            let key = Arc::as_ptr(t) as usize;
            let index = *textures.entry(key).or_insert_with(|| {
                let tr = txtr.push();
                let name = p.string(Some(&t.name));
                txtr.pair(tr, 0, name);
                txtr.u32(tr, 8, t.base.width);
                txtr.u32(tr, 12, t.base.height);
                txtr.u32(tr, 16, 1);
                txtr.u32(tr, 20, u32::from(t.srgb));
                txtr.u32(tr, 24, 1);
                txtr.u32(tr, 28, pix.len() as u32);
                txtr.u32(tr, 32, t.base.pixels.len() as u32);
                pix.extend_from_slice(&t.base.pixels);
                tr as u32
            });
            list.push(index);
        }
        let list = p.u32_list(list);
        modl.pair(r, 88, list);
        let first_sampler = smpl.count;
        for s in &model.samplers {
            let sr = smpl.push();
            let address = |a: super::model::wgpu::AddressMode| match a {
                super::model::wgpu::AddressMode::ClampToEdge => 1,
                super::model::wgpu::AddressMode::MirrorRepeat => 2,
                _ => 0,
            };
            smpl.u32(sr, 0, address(s.address_u));
            smpl.u32(sr, 4, address(s.address_v));
            smpl.u32(sr, 8, u32::from(s.mag_filter == super::model::wgpu::FilterMode::Linear));
            smpl.u32(sr, 12, u32::from(s.min_filter == super::model::wgpu::FilterMode::Linear));
            smpl.u32(sr, 16, u32::from(s.mipmap_filter == super::model::wgpu::MipmapFilterMode::Linear));
            smpl.f32(sr, 20, if s.mipmaps { 32.0 } else { 0.0 });
        }
        modl.pair(r, 96, (first_sampler as u32, model.samplers.len() as u32));
        let warnings = p.string_list(&model.warnings);
        modl.pair(r, 104, warnings);
    }
    // Assemble: header, section table, sections at multiples of 16.
    let u32_bytes: Vec<u8> = p.u32s.iter().flat_map(|v| v.to_le_bytes()).collect();
    let f32_bytes: Vec<u8> = p.f32s.iter().flat_map(|v| v.to_le_bytes()).collect();
    let sections: Vec<(&str, usize, usize, Vec<u8>)> = vec![
        ("STRG", 1, p.strings.len(), p.strings),
        ("U32S", 4, u32_bytes.len() / 4, u32_bytes),
        ("F32S", 4, f32_bytes.len() / 4, f32_bytes),
        ("MODL", 120, modl.count, modl.bytes),
        ("MESH", 24, mesh.count, mesh.bytes),
        ("PRIM", 64, prim.count, prim.bytes),
        ("MTGT", 24, mtgt.count, mtgt.bytes),
        ("MTRL", 336, mtrl.count, mtrl.bytes),
        ("TXTR", 40, txtr.count, txtr.bytes),
        ("SMPL", 24, smpl.count, smpl.bytes),
        ("NODE", 148, node.count, node.bytes),
        ("SKIN", 28, skin.count, skin.bytes),
        ("ANIM", 16, anim.count, anim.bytes),
        ("CHAN", 32, chan.count, chan.bytes),
        ("VTX0", 1, vtx.len(), vtx),
        ("IDX0", 1, idx.len(), idx),
        ("SKV0", 1, skv.len(), skv),
        ("PIX0", 1, pix.len(), pix),
    ];
    let mut out = vec![0u8; 32 + sections.len() * 24];
    out[0..4].copy_from_slice(b"CBMD");
    out[4..6].copy_from_slice(&1u16.to_le_bytes());
    out[6..8].copy_from_slice(&0u16.to_le_bytes());
    out[8..12].copy_from_slice(&(sections.len() as u32).to_le_bytes());
    for (i, (tag, size, count, bytes)) in sections.into_iter().enumerate() {
        while out.len() % 16 != 0 {
            out.push(0);
        }
        let at = 32 + i * 24;
        let offset = out.len() as u32;
        out[at..at + 4].copy_from_slice(tag.as_bytes());
        out[at + 4..at + 8].copy_from_slice(&(size as u32).to_le_bytes());
        out[at + 8..at + 12].copy_from_slice(&(count as u32).to_le_bytes());
        out[at + 16..at + 20].copy_from_slice(&offset.to_le_bytes());
        out[at + 20..at + 24].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&bytes);
    }
    let length = out.len() as u32;
    out[16..20].copy_from_slice(&length.to_le_bytes());
    out
}
