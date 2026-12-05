//! The model renderer: models on the GPU, instances, culling, level of detail, animation, the
//! ground, the sky and the draws of one eye pass; and the paced uploader of the loading thread.

pub(crate) mod gpu;
pub(crate) mod models;
pub(crate) mod multiview;
pub(crate) mod post;
pub(crate) mod shadows;
mod uploader;

pub use models::{AnimationInfo, ModelInfo, RendererOptions};
pub use multiview::MultiviewMode;
pub use post::BloomSettings;
pub use shadows::ShadowSettings;
pub(crate) use uploader::{ModelUploader, PreparedModel};
pub use uploader::UploadPace;
