//! The optional GPU helpers of the glyph atlas: [`GlyphAtlas::create_texture`] makes a `wgpu`
//! texture of the atlas, [`GlyphAtlas::upload_to`] writes the changed region into one. The atlas
//! itself never needs them (an application may upload its pixels any way it likes, a graphics
//! library's own texture for example).

use crate::text::atlas::{AtlasPixelFormat, AtlasRect, GlyphAtlas};

impl GlyphAtlas {
    /// The texture format that holds the atlas's texels: `R8Unorm` for
    /// [`AtlasPixelFormat::Alpha8`], `Rgba8Unorm` for the two RGBA forms (the coverage is linear
    /// data, and white is white in either encoding; an `Rgba8UnormSrgb` texture holds them too).
    pub fn texture_format(&self) -> wgpu::TextureFormat {
        match self.format() {
            AtlasPixelFormat::Alpha8 => wgpu::TextureFormat::R8Unorm,
            AtlasPixelFormat::Rgba8 | AtlasPixelFormat::Rgba8Premultiplied => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// Makes a texture of the atlas's size and format ([`texture_format`](GlyphAtlas::texture_format);
    /// one mip level; TEXTURE_BINDING and COPY_DST), writes every texel into it and takes the dirty
    /// region (it is all written). Make it again whenever the atlas has grown.
    pub fn create_texture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, label: Option<&str>) -> wgpu::Texture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label,
            size: wgpu::Extent3d { width: self.width(), height: self.height(), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.texture_format(),
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.take_dirty();
        write_region(queue, &texture, AtlasRect::new(0, 0, self.width(), self.height()), self.format().bytes_per_pixel(), self.pixels());
        texture
    }

    /// Writes the region changed since the last upload into `texture` (mip level 0) and takes it:
    /// Ok(true) when something was written, Ok(false) when nothing had changed. The texture must be
    /// the atlas's size, with COPY_DST, in a format of the atlas's texel size (`R8Unorm` for
    /// Alpha8; `Rgba8Unorm` or `Rgba8UnormSrgb` for the RGBA forms) - for example a graphics
    /// library's RGBA texture made from [`pixels`](GlyphAtlas::pixels) without mipmaps. Err, and
    /// nothing written or taken, when it is not: after the atlas has GROWN, make the texture again
    /// at the new size ([`create_texture`](GlyphAtlas::create_texture)).
    pub fn upload_to(&mut self, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Result<bool, String> {
        let size = texture.size();
        if (size.width, size.height) != self.size() {
            return Err(format!("The texture is {} x {} texels and the glyph atlas {} x {}: the atlas has grown; make the texture again at the atlas's size (create_texture) and draw with the new one.", size.width, size.height, self.width(), self.height()));
        }
        let bpp = self.format().bytes_per_pixel();
        let fits = match texture.format() {
            wgpu::TextureFormat::R8Unorm => bpp == 1,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => bpp == 4,
            _ => false,
        };
        if !fits {
            return Err(format!("The texture's format is {:?}; the glyph atlas's texels ({:?}) go into {:?}: make the texture in that format.", texture.format(), self.format(), self.texture_format()));
        }
        if !texture.usage().contains(wgpu::TextureUsages::COPY_DST) {
            return Err("The texture was made without COPY_DST usage, so nothing can be written into it: make it with TextureUsages::COPY_DST.".to_string());
        }
        let Some(rect) = self.take_dirty() else {
            return Ok(false);
        };
        let texels = self.region_pixels(rect);
        write_region(queue, texture, rect, bpp, &texels);
        Ok(true)
    }
}

/// Writes tightly packed texels of a region into mip level 0 of a texture.
fn write_region(queue: &wgpu::Queue, texture: &wgpu::Texture, rect: AtlasRect, bytes_per_pixel: u32, texels: &[u8]) {
    if rect.is_empty() {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: rect.x, y: rect.y, z: 0 }, aspect: wgpu::TextureAspect::All },
        texels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(rect.width * bytes_per_pixel), rows_per_image: Some(rect.height) },
        wgpu::Extent3d { width: rect.width, height: rect.height, depth_or_array_layers: 1 },
    );
}
