//! Pictures for the drawing (C# `CodeBrix.Imaging.Drawing.Images`): [`ImageSource`] (a copy of
//! straight-alpha RGBA pixels that were DECODED elsewhere - by the managed side, with
//! CodeBrix.Imaging - or the picture-pixels form; this crate decodes no image file format),
//! [`SpriteSheet`] (the
//! frames of a sprite), [`ImageSampling`], [`SpritePlayback`] and [`LivePicture`] (a picture whose
//! pixels change in place; Not in C#). They are drawn by
//! [`ImageShape`](crate::shapes::ImageShape) and [`SpriteShape`](crate::shapes::SpriteShape).

mod image_sampling;
mod image_source;
mod image_source_pixels;
mod live_picture;
mod sprite_playback;
mod sprite_sheet;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_live_picture;
#[cfg(test)]
mod tests_pixels;

pub use image_sampling::ImageSampling;
pub use image_source::ImageSource;
pub use live_picture::LivePicture;
pub(crate) use live_picture::PixelRegion;
pub use sprite_playback::SpritePlayback;
pub use sprite_sheet::SpriteSheet;
