//! Images: animated textures - frames with durations shown as an ordinary
//! scene texture whose picture follows the scene time.

mod animated_texture;

pub(crate) use animated_texture::AnimatedTexture;
pub use animated_texture::{AnimatedTextureInfo, AnimatedTextureOptions};
