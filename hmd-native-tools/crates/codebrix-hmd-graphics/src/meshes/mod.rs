//! Meshes the application builds itself: [`MeshVertex`], [`MeshData`] and the generated
//! [`MeshShapes`] (C#: the types of the same names), lit by [`LitMaterial`]s and placed as mesh
//! instances ([`Scene::create_mesh_instance`](crate::Scene::create_mesh_instance)).

mod mesh_data;
mod mesh_shapes;
mod mesh_vertex;
pub(crate) mod renderer;

pub use mesh_data::MeshData;
pub use mesh_shapes::MeshShapes;
pub use mesh_vertex::MeshVertex;
pub use renderer::{LitAlphaMode, LitMaterial};
