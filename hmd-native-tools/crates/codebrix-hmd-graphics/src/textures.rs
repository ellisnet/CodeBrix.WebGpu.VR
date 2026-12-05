//! Textures made from decoded pixels: [`TextureOptions`] and the scene's texture table. Images
//! are decoded by the managed side (or drawn by the native text and 2D renderers) and arrive as
//! RGBA8 pixels; the mip chain is made here on the CPU.

use std::sync::Arc;

use crate::data::MipLevel;
use crate::data::mips::mip_chain;
use crate::error::GraphicsError;
use crate::render::gpu::{GpuTexture, upload_levels};

/// How a texture is made from pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureOptions {
    /// True for colour (sRGB-encoded texels, decoded by the GPU when sampled); false for data
    /// (normal maps, occlusion/roughness/metallic).
    pub srgb: bool,
    /// Make and upload a mip chain (box filter in linear light for colour). Off for pictures that
    /// are only ever shown at about their own size and change often (panels).
    pub mipmaps: bool,
    /// For an alpha-tested texture: the cutoff whose coverage every mip level keeps (so cut-out
    /// leaves do not thin out with distance); None for none.
    pub alpha_cutoff: Option<f32>,
    /// A name for debugging tools.
    pub label: Option<String>,
}

impl Default for TextureOptions {
    /// A colour texture with mipmaps.
    fn default() -> TextureOptions {
        TextureOptions { srgb: true, mipmaps: true, alpha_cutoff: None, label: None }
    }
}

/// A rectangle of pixels: left, top, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    /// The left edge, pixels from the left.
    pub x: u32,
    /// The top edge, pixels from the top.
    pub y: u32,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
}

pub(crate) struct TextureEntry {
    pub(crate) gpu: Arc<GpuTexture>,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) options: TextureOptions,
    /// The level-0 pixels, kept for a mipmapped texture so that an update can make its chain
    /// again (a texture without mipmaps keeps none: an update writes the GPU texture only).
    base: Option<Vec<u8>>,
}

/// Checks a pixel buffer against a size.
fn check(width: u32, height: u32, pixels: &[u8]) -> Result<(), GraphicsError> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(GraphicsError::new(format!("A texture is 1 to 8192 pixels on each side; {width} x {height} was asked for.")));
    }
    let expected = width as usize * height as usize * 4;
    if pixels.len() != expected {
        return Err(GraphicsError::new(format!("{width} x {height} RGBA8 pixels take {expected} bytes, but {} were given.", pixels.len())));
    }
    Ok(())
}

pub(crate) fn make_texture(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, pixels: &[u8], options: &TextureOptions) -> Result<TextureEntry, GraphicsError> {
    check(width, height, pixels)?;
    let base = MipLevel { width, height, pixels: pixels.to_vec() };
    let levels = if options.mipmaps { mip_chain(&base, options.srgb, options.alpha_cutoff) } else { vec![base] };
    let label = options.label.clone().unwrap_or_else(|| "codebrix-hmd-graphics texture".to_string());
    let gpu = Arc::new(upload_levels(device, queue, &label, &levels, options.srgb));
    Ok(TextureEntry { gpu, width, height, options: options.clone(), base: options.mipmaps.then(|| levels.into_iter().next().expect("level 0").pixels) })
}

/// A texture made on any thread ([`PreparedTexture::new`]): its mip chain computed and
/// uploaded there, so that adding it to the scene ([`crate::Scene::insert_texture`]) costs the
/// render thread nothing. Taken once.
#[derive(Default)]
pub struct PreparedTexture {
    entry: std::sync::Mutex<Option<TextureEntry>>,
}

impl std::fmt::Debug for PreparedTexture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedTexture").finish_non_exhaustive()
    }
}

impl PreparedTexture {
    /// Makes a texture on the calling thread with `device` and `queue` (the scene's; a GPU queue
    /// may be written from any thread): the mip chain on the CPU, the upload queued.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32, pixels: &[u8], options: &TextureOptions) -> Result<PreparedTexture, GraphicsError> {
        Ok(PreparedTexture { entry: std::sync::Mutex::new(Some(make_texture(device, queue, width, height, pixels, options)?)) })
    }

    pub(crate) fn take(&self) -> Option<TextureEntry> {
        self.entry.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl TextureEntry {
    /// An entry for a texture made elsewhere (an animated texture's bound texture, a sprite
    /// canvas): no level-0 copy is kept, so updates write the GPU texture only.
    pub(crate) fn from_gpu(gpu: Arc<GpuTexture>, width: u32, height: u32, options: TextureOptions) -> TextureEntry {
        TextureEntry { gpu, width, height, options, base: None }
    }

    /// Writes new pixels into a rectangle of level 0 (`rect` None: the whole texture), and makes
    /// a mipmapped texture's chain again.
    pub(crate) fn update(&mut self, queue: &wgpu::Queue, rect: Option<PixelRect>, pixels: &[u8]) -> Result<(), GraphicsError> {
        let rect = rect.unwrap_or(PixelRect { x: 0, y: 0, width: self.width, height: self.height });
        if rect.width == 0 || rect.height == 0 || rect.x.checked_add(rect.width).is_none_or(|r| r > self.width) || rect.y.checked_add(rect.height).is_none_or(|b| b > self.height) {
            return Err(GraphicsError::new(format!("The rectangle {rect:?} is not inside the {} x {} texture.", self.width, self.height)));
        }
        check(rect.width, rect.height, pixels)?;
        match &mut self.base {
            Some(base) => {
                for row in 0..rect.height as usize {
                    let at = ((rect.y as usize + row) * self.width as usize + rect.x as usize) * 4;
                    base[at..at + rect.width as usize * 4].copy_from_slice(&pixels[row * rect.width as usize * 4..(row + 1) * rect.width as usize * 4]);
                }
                let levels = mip_chain(&MipLevel { width: self.width, height: self.height, pixels: base.clone() }, self.options.srgb, self.options.alpha_cutoff);
                for (level, mip) in levels.iter().enumerate() {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo { texture: &self.gpu.texture, mip_level: level as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        &mip.pixels,
                        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(mip.width * 4), rows_per_image: Some(mip.height) },
                        wgpu::Extent3d { width: mip.width, height: mip.height, depth_or_array_layers: 1 },
                    );
                }
            }
            None => queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.gpu.texture, mip_level: 0, origin: wgpu::Origin3d { x: rect.x, y: rect.y, z: 0 }, aspect: wgpu::TextureAspect::All },
                pixels,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(rect.width * 4), rows_per_image: Some(rect.height) },
                wgpu::Extent3d { width: rect.width, height: rect.height, depth_or_array_layers: 1 },
            ),
        }
        Ok(())
    }
}
