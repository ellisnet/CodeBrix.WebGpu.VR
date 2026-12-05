//! [`ModelVertex`] and [`ModelSkinVertex`]: one vertex of a model's shared vertex buffer (64
//! bytes) and the skinning data of one vertex (24 bytes) (C#: the types of the same names). The
//! layout is the model-data (CBMD) blob's; this crate's renderer does not upload it as it is but
//! packs each vertex to 32 bytes and each skin vertex to 12 (`render/gpu.rs`),
//! because vertex fetch limits the development GPU.

use glam::{Vec2, Vec3, Vec4};

/// One vertex of a [`ModelData`](crate::ModelData)'s shared vertex buffer (64 bytes, C#: `ModelVertex`):
/// position, normal, tangent (xyz + handedness in w), two texture-coordinate sets and a
/// 16-bit-per-channel colour. A primitive's indices are relative to its
/// [`ModelPrimitive::base_vertex`](crate::data::ModelPrimitive::base_vertex).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelVertex {
    /// The position in mesh space (offset 0, Float32x3; C#: `Position`).
    pub position: Vec3,
    /// The normal (offset 12, Float32x3; unit length; C#: `Normal`).
    pub normal: Vec3,
    /// The tangent: xyz along +U, w = +1 or -1 for the bitangent's sign (offset 24, Float32x4);
    /// zero when the primitive has none (C#: `Tangent`). An array, not a `Vec4`: glam's `Vec4` is
    /// 16-byte aligned and would move the field to offset 32.
    pub tangent: [f32; 4],
    /// TEXCOORD_0 (offset 40, Float32x2; 0,0 = the texture's top-left corner; C#: `TexCoord0`).
    pub tex_coord0: Vec2,
    /// TEXCOORD_1 (offset 48, Float32x2), or zero (C#: `TexCoord1`).
    pub tex_coord1: Vec2,
    /// COLOR_0 as red, green, blue, alpha (offset 56, read as Unorm16x4; 65535 = 1; C#:
    /// `ColorR`, `ColorG`, `ColorB`, `ColorA`).
    pub color: [u16; 4],
}

const _: () = assert!(std::mem::size_of::<ModelVertex>() == 64);

// SAFETY: `repr(C)`, every field plain old data (f32s and u16s), 64 bytes without padding (checked
// above), so every bit pattern is a valid vertex and the bytes of the blob can be read as one.
unsafe impl bytemuck::Zeroable for ModelVertex {}
unsafe impl bytemuck::Pod for ModelVertex {}


impl ModelVertex {
    /// The size in bytes (C#: `Size`).
    pub const SIZE: usize = 64;

    /// Appends the vertex's 64 bytes, little-endian, in the GPU layout (not in the original:
    /// the bytes are written field by field instead of reinterpreting memory).
    pub fn write_bytes(&self, out: &mut Vec<u8>) {
        for v in self.position.to_array().into_iter().chain(self.normal.to_array()).chain(self.tangent).chain(self.tex_coord0.to_array()).chain(self.tex_coord1.to_array()) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for c in self.color {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }

    /// The colour as floats 0..1 (C#: the `Color` getter).
    pub fn color_vector(&self) -> Vec4 {
        Vec4::new(self.color[0] as f32, self.color[1] as f32, self.color[2] as f32, self.color[3] as f32) / 65535.0
    }

    /// Sets the colour from floats, clamped to 0..1 and rounded (C#: the `Color` setter).
    pub fn set_color_vector(&mut self, value: Vec4) {
        let clamped = value.clamp(Vec4::ZERO, Vec4::ONE) * 65535.0;
        self.color = [(clamped.x + 0.5) as u16, (clamped.y + 0.5) as u16, (clamped.z + 0.5) as u16, (clamped.w + 0.5) as u16];
    }
}

/// The skinning data of one vertex of a skinned primitive (24 bytes, C#: `ModelSkinVertex`), in
/// the model's separate skin buffer: four joint indices (into the skin's joint list) and their
/// weights (normalised to sum to 1).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelSkinVertex {
    /// The four joints (offset 0, read as Uint16x4; C#: `Joint0` to `Joint3`).
    pub joints: [u16; 4],
    /// The four weights (offset 8, Float32x4; C#: `Weights`; an array, as glam's `Vec4` is
    /// 16-byte aligned).
    pub weights: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<ModelSkinVertex>() == 24);

// SAFETY: as for `ModelVertex`: `repr(C)`, u16s then f32s, 24 bytes without padding.
unsafe impl bytemuck::Zeroable for ModelSkinVertex {}
unsafe impl bytemuck::Pod for ModelSkinVertex {}


impl ModelSkinVertex {
    /// The size in bytes (C#: `Size`).
    pub const SIZE: usize = 24;

    /// Appends the 24 bytes, little-endian, in the GPU layout (not in the original).
    pub fn write_bytes(&self, out: &mut Vec<u8>) {
        for j in self.joints {
            out.extend_from_slice(&j.to_le_bytes());
        }
        for w in self.weights {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec4;

    use super::{ModelSkinVertex, ModelVertex};

    #[test]
    fn the_layout_matches_the_offsets() {
        assert_eq!(std::mem::offset_of!(ModelVertex, normal), 12);
        assert_eq!(std::mem::offset_of!(ModelVertex, tangent), 24);
        assert_eq!(std::mem::offset_of!(ModelVertex, tex_coord0), 40);
        assert_eq!(std::mem::offset_of!(ModelVertex, tex_coord1), 48);
        assert_eq!(std::mem::offset_of!(ModelVertex, color), 56);
        assert_eq!(std::mem::align_of::<ModelVertex>(), 4);
        assert_eq!(ModelSkinVertex::SIZE, 24);
    }

    #[test]
    fn the_colour_round_trips_through_unorm16() {
        let mut vertex = ModelVertex::default();
        vertex.set_color_vector(Vec4::new(1.0, 0.5, 0.0, 2.0));
        assert_eq!(vertex.color, [65535, 32768, 0, 65535]);
        assert!((vertex.color_vector().y - 0.5).abs() < 1e-4);
    }
}
