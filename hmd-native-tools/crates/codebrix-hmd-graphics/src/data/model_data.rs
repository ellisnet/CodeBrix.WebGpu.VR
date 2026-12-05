//! [`ModelData`]: one loaded glTF model on the CPU, ready to be handed to the renderer (or
//! queried without a GPU); [`TextureData`] and [`SamplerInfo`].

use std::sync::{Arc, OnceLock};

use crate::cbmd::ModelDataSet;
use crate::error::GraphicsError;

use glam::{Mat4, Vec3};

use crate::animation::Pose;
use crate::bounds::Aabb;
use crate::data::{MaterialAlphaMode, ModelAnimation, ModelMaterial, ModelMesh, ModelNode, ModelSkin, ModelSkinVertex, ModelVertex};

/// One level of a texture's mip chain: RGBA8 pixels, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MipLevel {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, RGBA.
    pub pixels: Vec<u8>,
}

/// A decoded texture (RGBA8, level 0 as it arrived), shared between every model that uses it
/// (two models of one blob that name one texture hold the same `Arc`), with its mip chain made
/// on the CPU on first use.
#[derive(Debug)]
pub struct TextureData {
    /// A name for messages and debug labels: the image's name in the blob, or the model and
    /// texture index.
    pub name: String,
    /// A key under which equal textures are shared on the GPU (two textures with the same
    /// address, colour space and size are uploaded once), or None: shared only by `Arc`.
    pub address: Option<String>,
    /// True when the texture holds colour (base colour, emissive): its texels are sRGB-encoded
    /// and the GPU decodes them; false for data (normals, occlusion/roughness/metallic).
    pub srgb: bool,
    /// The size of the source image (the managed side has already reduced it to its
    /// `MaxTextureSize`).
    pub source_size: (u32, u32),
    /// The full-size level.
    pub base: MipLevel,
    /// The alpha cutoff the mip chain keeps the coverage for (a MASK material's base colour),
    /// or None.
    pub alpha_cutoff: Option<f32>,
    /// False when only level 0 is uploaded (the blob's "no mipmaps" texture flag).
    pub mipmaps: bool,
    mips: OnceLock<Vec<MipLevel>>,
}

impl TextureData {
    /// A texture from decoded pixels, with a mip chain.
    pub fn new(name: String, address: Option<String>, srgb: bool, source_size: (u32, u32), base: MipLevel, alpha_cutoff: Option<f32>) -> TextureData {
        TextureData { name, address, srgb, source_size, base, alpha_cutoff, mipmaps: true, mips: OnceLock::new() }
    }

    /// Every mip level, the full size first, down to 1 x 1 (only the full size when
    /// [`TextureData::mipmaps`] is false). Made on the first call (box filter; sRGB textures are
    /// averaged in linear light; for an alpha-tested texture each level's alpha is scaled so that
    /// the share of texels above the cutoff stays that of the full-size level, so that foliage
    /// does not thin out with distance).
    pub fn mip_levels(&self) -> &[MipLevel] {
        self.mips.get_or_init(|| if self.mipmaps { crate::data::mips::mip_chain(&self.base, self.srgb, self.alpha_cutoff) } else { vec![self.base.clone()] })
    }

    /// The bytes the whole mip chain takes on the GPU (RGBA8).
    pub fn gpu_bytes(&self) -> u64 {
        let (mut w, mut h, mut total) = (u64::from(self.base.width), u64::from(self.base.height), 0u64);
        loop {
            total += w * h * 4;
            if !self.mipmaps || (w == 1 && h == 1) {
                return total;
            }
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
    }
}

/// How a texture slot is sampled (from the glTF sampler).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SamplerInfo {
    /// Wrapping across (S).
    pub address_u: wgpu::AddressMode,
    /// Wrapping down (T).
    pub address_v: wgpu::AddressMode,
    /// Magnification filter.
    pub mag_filter: wgpu::FilterMode,
    /// Minification filter.
    pub min_filter: wgpu::FilterMode,
    /// Filter between mip levels.
    pub mipmap_filter: wgpu::MipmapFilterMode,
    /// False when the glTF sampler asks for no mipmaps (the renderer still uses its own
    /// filtering for minification with mipmaps: forests need them in VR).
    pub mipmaps: bool,
}

impl Default for SamplerInfo {
    fn default() -> SamplerInfo {
        SamplerInfo {
            address_u: wgpu::AddressMode::Repeat,
            address_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            mipmaps: true,
        }
    }
}

/// One model on the CPU, made from a model-data blob ([`ModelData::from_blob`]); the scene
/// uploads it ([`crate::Scene::add_model`], or paced on a loading thread). It is `Send`, so a
/// large model is made and uploaded on another thread while the frames go on.
#[derive(Debug)]
pub struct ModelData {
    /// The model's name (the file name without its folder, or the name given to the loader).
    pub name: String,
    /// Every vertex of every primitive (primitives index into it from their base vertex).
    pub vertices: Vec<ModelVertex>,
    /// Every primitive's triangle-list indices, relative to the primitive's base vertex.
    pub indices: Vec<u32>,
    /// The skinning data of the skinned primitives' vertices.
    pub skin_vertices: Vec<ModelSkinVertex>,
    /// The meshes and their primitives.
    pub meshes: Vec<ModelMesh>,
    /// The materials.
    pub materials: Vec<ModelMaterial>,
    /// The material of primitives that name none (glTF's default material).
    pub default_material: ModelMaterial,
    /// Every node, by glTF index.
    pub nodes: Vec<ModelNode>,
    /// The root nodes of the scene.
    pub root_nodes: Vec<usize>,
    /// The skins.
    pub skins: Vec<ModelSkin>,
    /// The animation clips.
    pub animations: Vec<ModelAnimation>,
    /// The textures the materials' slots name.
    pub textures: Vec<Arc<TextureData>>,
    /// The samplers the materials' slots name.
    pub samplers: Vec<SamplerInfo>,
    /// The extensions the file says it uses.
    pub extensions_used: Vec<String>,
    /// What the loader left out or approximated.
    pub warnings: Vec<String>,
}

impl ModelData {
    /// The number of triangles drawn for one instance (every primitive of every in-scene mesh
    /// node).
    pub fn triangle_count(&self) -> u64 {
        self.nodes
            .iter()
            .filter(|node| node.in_scene)
            .filter_map(|node| node.mesh.and_then(|mesh| self.meshes.get(mesh)))
            .flat_map(|mesh| mesh.primitives.iter())
            .map(|primitive| u64::from(primitive.triangle_count()))
            .sum()
    }

    /// The index of the animation clip with this name.
    pub fn find_animation(&self, name: &str) -> Option<usize> {
        self.animations.iter().position(|clip| clip.name.as_deref() == Some(name))
    }

    /// The index of the node with this name.
    pub fn find_node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.name.as_deref() == Some(name))
    }

    /// The material of a primitive.
    pub fn primitive_material(&self, material: Option<usize>) -> &ModelMaterial {
        material.and_then(|m| self.materials.get(m)).unwrap_or(&self.default_material)
    }

    /// True when any material is alpha-blended.
    pub fn has_blended_parts(&self) -> bool {
        self.materials.iter().any(|m| m.alpha_mode == MaterialAlphaMode::Blend)
    }

    /// The rest pose (every node at its default transform).
    pub fn rest_pose(&self) -> Pose {
        Pose::rest(self)
    }

    /// The pose at `time` seconds into animation clip `clip` (None: the rest pose). The time is
    /// used as given: wrap it yourself for a loop (see [`ModelAnimation::duration`]).
    pub fn sample_pose(&self, clip: Option<usize>, time: f32) -> Pose {
        let mut pose = Pose::rest(self);
        if let Some(clip) = clip.and_then(|c| self.animations.get(c)) {
            pose.apply_clip(self, clip, time);
        }
        pose.update_world(self);
        pose
    }

    /// The model-space bounds in the rest pose (skinned meshes in their bind shape, as the
    /// skeleton's rest pose places them).
    pub fn bounds(&self) -> Aabb {
        crate::animation::pose_bounds(self, &self.rest_pose())
    }

    /// The model-space bounds of a pose.
    pub fn pose_bounds(&self, pose: &Pose) -> Aabb {
        crate::animation::pose_bounds(self, pose)
    }

    /// The model-space bounds that hold the model in its rest pose and throughout every
    /// animation clip (each clip sampled 32 times over its duration): what the renderer culls
    /// against.
    pub fn animated_bounds(&self) -> Aabb {
        let mut bounds = self.bounds();
        for (index, clip) in self.animations.iter().enumerate() {
            let duration = clip.duration();
            for step in 0..=32 {
                let pose = self.sample_pose(Some(index), duration * step as f32 / 32.0);
                bounds = bounds.union(&crate::animation::pose_bounds(self, &pose));
            }
        }
        bounds
    }

    /// The model-space matrix of node `node` in `pose` (for attaching things to a node, such
    /// as an animal to the Avian's hands).
    pub fn node_matrix(&self, pose: &Pose, node: usize) -> Option<Mat4> {
        pose.world.get(node).copied()
    }

    /// The bytes the model's textures take on the GPU (shared textures counted once per model).
    pub fn texture_bytes(&self) -> u64 {
        self.textures.iter().map(|t| t.gpu_bytes()).sum()
    }

    /// The centre of the rest-pose bounds.
    pub fn center(&self) -> Vec3 {
        self.bounds().center()
    }
}

impl ModelData {
    /// The owned model `index` of a read blob: vertices and skin vertices copied out of the blob
    /// (64 and 24 bytes each, as the managed `ModelVertex` / `ModelSkinVertex` are laid out),
    /// 16-bit indices widened to 32 bits, and every texture the model uses as a shared
    /// [`TextureData`] (`textures` holds one `Arc` per texture of the WHOLE set, made once per
    /// set with [`ModelData::blob_textures`], so that two models of one blob share their
    /// textures). A texture that a MASK material uses as its base colour gets that material's
    /// alpha cutoff, so its mip chain keeps the cut-out's coverage.
    pub fn from_blob(set: &ModelDataSet<'_>, index: usize, textures: &[Arc<TextureData>]) -> Result<ModelData, GraphicsError> {
        let model = set.models.get(index).ok_or_else(|| GraphicsError::new(format!("The model data holds {} model(s); there is no model {index}.", set.models.len())))?;
        if textures.len() != set.textures.len() {
            return Err(GraphicsError::new(format!("{} shared textures were given for a set of {}; make them with ModelData::blob_textures from the same set.", textures.len(), set.textures.len())));
        }
        let vertices: Vec<ModelVertex> = model.vertex_bytes.chunks_exact(ModelVertex::SIZE).map(bytemuck::pod_read_unaligned).collect();
        let indices: Vec<u32> = match model.index_format {
            wgpu::IndexFormat::Uint16 => model.index_bytes.chunks_exact(2).map(|c| u32::from(u16::from_le_bytes([c[0], c[1]]))).collect(),
            wgpu::IndexFormat::Uint32 => model.index_bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
        };
        let skin_vertices: Vec<ModelSkinVertex> = model.skin_bytes.chunks_exact(ModelSkinVertex::SIZE).map(bytemuck::pod_read_unaligned).collect();
        let model_textures: Vec<Arc<TextureData>> = model.textures.iter().map(|&t| textures[t].clone()).collect();
        Ok(ModelData {
            name: model.name.clone(),
            vertices,
            indices,
            skin_vertices,
            meshes: model.meshes.clone(),
            materials: model.materials.clone(),
            default_material: model.default_material.clone(),
            nodes: model.nodes.clone(),
            root_nodes: model.root_nodes.clone(),
            skins: model.skins.clone(),
            animations: model.animations.clone(),
            textures: model_textures,
            samplers: model.samplers.clone(),
            extensions_used: Vec::new(),
            warnings: model.warnings.clone(),
        })
    }

    /// The textures of a read blob as shared [`TextureData`] (pixels copied out of the blob), one
    /// per texture of the set, for [`ModelData::from_blob`]. The alpha cutoff of a texture is the
    /// lowest cutoff of the MASK materials (of any model of the set) that use it as base colour.
    pub fn blob_textures(set: &ModelDataSet<'_>) -> Vec<Arc<TextureData>> {
        let mut cutoffs: Vec<Option<f32>> = vec![None; set.textures.len()];
        for model in &set.models {
            for material in model.materials.iter().chain(std::iter::once(&model.default_material)) {
                if material.alpha_mode == MaterialAlphaMode::Mask
                    && let Some(local) = material.base_color_texture.texture
                    && let Some(&shared) = model.textures.get(local)
                {
                    let cutoff = &mut cutoffs[shared];
                    *cutoff = Some(cutoff.map_or(material.alpha_cutoff, |c: f32| c.min(material.alpha_cutoff)));
                }
            }
        }
        set.textures
            .iter()
            .enumerate()
            .map(|(index, t)| {
                let name = t.name.clone().unwrap_or_else(|| format!("texture {index}"));
                let mut data = TextureData::new(name, None, t.srgb, (t.width, t.height), MipLevel { width: t.width, height: t.height, pixels: t.pixels.to_vec() }, cutoffs[index]);
                data.mipmaps = t.mipmaps;
                Arc::new(data)
            })
            .collect()
    }

    /// Reads a whole blob into owned models (the textures shared between them).
    pub fn all_from_blob(bytes: &[u8]) -> Result<Vec<ModelData>, GraphicsError> {
        let set = ModelDataSet::read(bytes)?;
        let textures = ModelData::blob_textures(&set);
        (0..set.models.len()).map(|i| ModelData::from_blob(&set, i, &textures)).collect()
    }
}
