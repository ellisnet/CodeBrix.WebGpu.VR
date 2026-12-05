//! `ImageSource`: a picture as DECODED pixels (C# `ImageSource`).

use std::borrow::Cow;
use std::sync::Arc;

use peniko::{ImageAlphaType, ImageData, ImageFormat};

use crate::geometry::Rectangle;
use crate::images::LivePicture;

/// A picture to draw with an [`ImageShape`](crate::shapes::ImageShape) (or as the frames of a
/// [`SpriteSheet`](crate::images::SpriteSheet)): a copy of straight-alpha RGBA pixels (C#
/// `ImageSource`). The renderer premultiplies them on the GPU.
///
/// TWO WAYS TO SUPPLY A PICTURE. (1) DECODED PIXELS: [`ImageSource::from_rgba`] and its
/// siblings take width x height x 4 bytes (straight alpha, sRGB-encoded, rows from the top) -
/// what the managed side decodes with CodeBrix.Imaging, or pixels a program makes itself.
/// (2) THE PICTURE-PIXELS FORM: [`ImageSource::from_picture_pixels`] reads a small "CBPX" header
/// followed by such pixels. This crate decodes NO image file format (no PNG or JPEG reader in the
/// native library): C#'s `FromEncoded` / `FromFile` / `FromImagingImage` decode on the managed
/// side and hand the pixels over. C#'s `FromPlaneImage` is [`ImageSource::from_plane_image`].
///
/// SHARING. A clone is the SAME picture (C# shares one reference): the pixels are kept once, and
/// the renderer uploads them to the GPU once and keeps the texture while any shape draws it.
/// Dropping the last clone releases the pixels (C# `Dispose`); the GPU texture goes once no frame
/// has used it for a while. A picture whose pixels change every frame is a
/// [`LivePicture`](crate::images::LivePicture) instead (Not in C#): its
/// [`image_source`](crate::images::LivePicture::image_source) is an `ImageSource` stand-in drawn
/// from the live picture's own texture.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageSource {
    data: ImageData,
}

/// Checks the buffer against the size; returns the byte length the picture needs.
fn check_buffer(available: usize, width: u32, height: u32) -> Result<usize, String> {
    if width < 1 || height < 1 {
        return Err(format!("A picture needs a width and a height of at least 1 pixel (it was {width} x {height})."));
    }
    let required = width as u64 * height as u64 * 4;
    if (available as u64) < required {
        return Err(format!("The buffer holds {available} bytes but a {width} x {height} picture needs {required}: pass width x height x 4 bytes (R, G, B, A per pixel, rows top to bottom)."));
    }
    Ok(required as usize)
}

impl ImageSource {
    fn from_vec(rgba: Vec<u8>, width: u32, height: u32) -> ImageSource {
        ImageSource { data: ImageData { data: peniko::Blob::new(Arc::new(rgba)), format: ImageFormat::Rgba8, alpha_type: ImageAlphaType::Alpha, width, height } }
    }

    /// A live picture's stand-in (its pixels are the live picture's, found by the blob's id).
    pub(crate) fn from_stand_in(data: ImageData) -> ImageSource {
        ImageSource { data }
    }

    /// The pixels as the CPU reads them: a live picture's as they are now; a live picture's
    /// stand-in whose picture is gone, transparent.
    fn pixels(&self) -> Cow<'_, [u8]> {
        if let Some(live) = LivePicture::find(self.data.data.id()) {
            return Cow::Owned(live.to_rgba());
        }
        let required = self.data.width as usize * self.data.height as usize * 4;
        let all = self.data.data.data();
        if all.len() >= required {
            Cow::Borrowed(all)
        } else {
            Cow::Owned(vec![0; required])
        }
    }

    /// Copies straight-alpha RGBA pixels (R, G, B, A per pixel, sRGB-encoded, rows top to bottom,
    /// no padding; C# `FromRgba`). The error says what is wrong with the buffer.
    pub fn from_rgba(rgba: &[u8], width: u32, height: u32) -> Result<ImageSource, String> {
        let length = check_buffer(rgba.len(), width, height)?;
        Ok(ImageSource::from_vec(rgba[..length].to_vec(), width, height))
    }

    /// Copies straight-alpha BGRA pixels (B, G, R, A per pixel; C# `FromBgra`).
    pub fn from_bgra(bgra: &[u8], width: u32, height: u32) -> Result<ImageSource, String> {
        let length = check_buffer(bgra.len(), width, height)?;
        let mut rgba = bgra[..length].to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        Ok(ImageSource::from_vec(rgba, width, height))
    }

    /// Takes ownership of straight-alpha RGBA pixels without copying them (the Rust form of
    /// `FromRgba` for a buffer the caller no longer needs).
    pub fn from_rgba_vec(rgba: Vec<u8>, width: u32, height: u32) -> Result<ImageSource, String> {
        let length = check_buffer(rgba.len(), width, height)?;
        let mut rgba = rgba;
        rgba.truncate(length);
        Ok(ImageSource::from_vec(rgba, width, height))
    }

    /// Copies a float plane image, converted with the planes' float-to-byte rule (C#
    /// `FromPlaneImage`): straight-alpha RGBA, each channel `(byte)(v * 255 + 0.5)` clamped.
    pub fn from_plane_image(image: &crate::planes::DrawingPlaneImage) -> Result<ImageSource, String> {
        ImageSource::from_rgba_vec(image.to_rgba(), image.width(), image.height())
    }

    /// The width, in pixels.
    pub fn width(&self) -> u32 {
        self.data.width
    }

    /// The height, in pixels.
    pub fn height(&self) -> u32 {
        self.data.height
    }

    /// The size, in pixels (width, height).
    pub fn size(&self) -> (u32, u32) {
        (self.data.width, self.data.height)
    }

    /// A new picture holding a copy of part of this one (C# `Crop`; sprite sheets cut their cells
    /// with it; of a live picture's stand-in, a copy of the live picture's pixels now). The error
    /// says what to do when the area is empty or reaches outside.
    pub fn crop(&self, area: Rectangle) -> Result<ImageSource, String> {
        self.check_area(area)?;
        let pixels = self.pixels();
        let all: &[u8] = &pixels;
        let row = self.data.width as usize * 4;
        let mut rgba = Vec::with_capacity(area.width as usize * area.height as usize * 4);
        for y in 0..area.height as usize {
            let start = (area.y as usize + y) * row + area.x as usize * 4;
            rgba.extend_from_slice(&all[start..start + area.width as usize * 4]);
        }
        Ok(ImageSource::from_vec(rgba, area.width as u32, area.height as u32))
    }

    /// A copy of the pixels as straight-alpha RGBA bytes (C# `ToRgba`; of a live picture's
    /// stand-in, the live picture's pixels now).
    pub fn to_rgba(&self) -> Vec<u8> {
        self.pixels().into_owned()
    }

    /// The error for an area that is empty or reaches outside the picture.
    pub(crate) fn check_area(&self, area: Rectangle) -> Result<(), String> {
        if area.width < 1 || area.height < 1 || area.x < 0 || area.y < 0 || area.right() > self.data.width as i32 || area.bottom() > self.data.height as i32 {
            return Err(format!("The area {area:?} must be at least 1 x 1 pixel and lie inside the {} x {} picture.", self.data.width, self.data.height));
        }
        Ok(())
    }

    /// The pixels as the renderer takes them.
    pub(crate) fn image_data(&self) -> &ImageData {
        &self.data
    }
}
