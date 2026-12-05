//! Sprites: retained lists of 2D sprites, shapes and text
//! ([`SpriteList`], C#'s `SpriteBatch`) drawn into SPRITE CANVASES - textures a panel shows or a
//! material samples - on the GPU, once when the list changes (never per eye).

mod canvas;
mod rectangle_f;
mod sprite_list;

pub(crate) use canvas::SpriteCanvases;
pub use canvas::SpriteCanvasOptions;
pub use rectangle_f::RectangleF;
pub use sprite_list::{BlendPreset, CircleOptions, SpriteList};
