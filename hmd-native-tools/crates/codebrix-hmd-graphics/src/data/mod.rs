//! A model on the CPU, as the managed side's glTF loader made it and a CBMD blob carried it: one
//! shared vertex and index array, materials, the node hierarchy, skins, animation clips and
//! decoded textures (mip chains are made here). The model types have the fields and meaning of
//! the C# model types of the same names; [`ModelData`] is the owned whole the renderer takes,
//! made from a blob by [`ModelData::from_blob`].

mod model_animation;
mod model_data;
mod model_material;
mod model_mesh;
mod model_node;
mod model_vertex;
pub(crate) mod mips;

pub use model_animation::{AnimationInterpolation, AnimationPath, ModelAnimation, ModelAnimationChannel};
pub use model_data::{MipLevel, ModelData, SamplerInfo, TextureData};
pub use model_material::{MaterialAlphaMode, ModelMaterial, ModelTextureKind, ModelTextureSlot};
pub use model_mesh::{ModelMesh, ModelMorphTarget, ModelPrimitive};
pub use model_node::{ModelNode, ModelSkin, NodeTransform};
pub use model_vertex::{ModelSkinVertex, ModelVertex};
